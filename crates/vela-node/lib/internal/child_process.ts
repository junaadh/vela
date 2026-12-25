// Ported from Node.js v26.12.1, lib/internal/child_process.js (MIT: see crates/vela-node/LICENSE).
// The code is Node's; Vela's changes are types, ES module imports and exports in place of
// `require` and `module.exports`, and what a `Vela:` comment says.

import EventEmitter, { type EventEmitter as EventEmitterInstance } from 'node:events';
import net from 'node:net';
import type { Server as NetServer, Socket as NetSocket } from 'node:net';
import dgram from 'node:dgram';
import dc from 'node:diagnostics_channel';
import assert from 'node:internal/assert';
import { ErrnoException, codes } from 'node:internal/errors';
import { inspect } from 'node:internal/util/inspect';
import {
  validateArray,
  validateObject,
  validateOneOf,
  validateString,
} from 'node:internal/validators';
import { SocketListReceive, SocketListSend } from 'node:internal/socket_list';
import { kDeserialize, kTransfer } from 'node:internal/worker/js_transferable';
import { symbols } from 'node:internal/async_hooks';
import { convertToValidSignal } from 'node:internal/util';
import { isArrayBufferView } from 'node:internal/util/types';
import { UDP } from 'node:internal/dgram';
import type { MessageChannelPipe } from 'node:internal/child_process/serialization';
import {
  UV_EACCES,
  UV_EAGAIN,
  UV_EINVAL,
  UV_EMFILE,
  UV_ENFILE,
  UV_ENOENT,
  UV_ENOSYS,
  UV_ESRCH,
} from 'node:internal/uv';
import {
  Process,
  constants as processConstants,
  spawnSync as spawnSyncBinding,
  type SpawnSyncOptions as SpawnSyncBindingOptions,
  type SpawnSyncResult,
  type StdioEntry,
} from 'vela:node/process_wrap';
import {
  WriteWrap,
  kReadBytesOrError,
  kArrayBufferOffset,
  kLastWriteWasAsync,
  streamBaseState,
} from 'vela:node/stream_wrap';
import { Pipe, constants as PipeConstants } from 'vela:node/pipe_wrap';
import { TCP } from 'vela:node/tcp_wrap';

const {
  ArrayIsArray,
  ArrayPrototypePush,
  ArrayPrototypeReduce,
  ArrayPrototypeSlice,
  FunctionPrototype,
  FunctionPrototypeCall,
  ObjectSetPrototypeOf,
  ReflectApply,
  StringPrototypeSlice,
  Symbol,
  Uint8Array,
} = primordials;
const SymbolDispose: typeof globalThis.Symbol.dispose = primordials.SymbolDispose;

const owner_symbol: typeof symbols.owner_symbol = symbols.owner_symbol;

const {
  ERR_INVALID_ARG_TYPE,
  ERR_INVALID_ARG_VALUE,
  ERR_INVALID_HANDLE_TYPE,
  ERR_INVALID_SYNC_FORK_INPUT,
  ERR_IPC_CHANNEL_CLOSED,
  ERR_IPC_DISCONNECTED,
  ERR_IPC_ONE_PIPE,
  ERR_IPC_SYNC_FORK,
  ERR_MISSING_ARGS,
} = codes;

const childProcessChannel = dc.channel('child_process');
const childProcessSpawn = dc.tracingChannel('child_process.spawn');

// Lazy loaded for startup performance.
let httpCommon: typeof import('node:_http_common') | undefined;

const MAX_HANDLE_RETRANSMISSIONS = 3;
const kChannelHandle: unique symbol = Symbol('kChannelHandle') as typeof kChannelHandle;
const kIsUsedAsStdio: unique symbol = Symbol('kIsUsedAsStdio') as typeof kIsUsedAsStdio;
const kPendingMessages: unique symbol = Symbol('kPendingMessages') as typeof kPendingMessages;

type SerializationMode = 'json' | 'advanced';
type SendCallback = (error: Error | null) => void;

interface SendOptions {
  keepOpen?: boolean;
  swallowErrors?: boolean;
}

/** A handle that can go through a channel. */
type NativeHandle = TCP | Pipe;

/** A message of Node's own through a channel. The one with a handle has the program's in `msg`. */
interface InternalMessage {
  cmd: string;
  type?: HandleType | null;
  msg?: unknown;
  key?: string;
  dgramType?: 'udp4' | 'udp6';
}

interface PendingMessage {
  callback: SendCallback | undefined;
  message: unknown;
  handle: NativeHandle;
  options: SendOptions;
  retransmissions: number;
}

interface QueuedMessage {
  callback: SendCallback | undefined;
  handle: object | null;
  options: SendOptions | boolean | undefined;
  message: unknown;
}

type Channel = MessageChannelPipe & {
  /** Object where socket lists will live */
  sockets: {
    got: Record<string, SocketListReceive>;
    send: Record<string, SocketListSend>;
  };
};

/** An end of a channel: `process` or a `ChildProcess`. */
interface ChannelTarget extends EventEmitterInstance {
  connected: boolean;
  channel: Control | null;
  [kChannelHandle]: Channel | null;
  _handleQueue: QueuedMessage[] | null;
  _pendingMessage: PendingMessage | null;
  send(message: unknown, handle?: unknown, options?: unknown, callback?: SendCallback): boolean;
  _send(message: unknown, handle?: object | null, options?: SendOptions | boolean, callback?: SendCallback): boolean;
  disconnect(): void;
  _disconnect(): void;
}

/** What has an exit code and streams that close. */
interface Closing extends EventEmitterInstance {
  _closesNeeded: number;
  _closesGot: number;
  exitCode: number | null;
  signalCode: string | null;
}

/** Something given as a child's stream that has a handle. */
interface UsedStream {
  handle?: object | null;
  _handle?: object | null;
  fd?: number;
  pause(): void;
  readableFlowing: boolean | null;
  _readableState: { reading: boolean };
  [kIsUsedAsStdio]?: boolean;
}

interface ChildStdio extends StdioEntry {
  handle?: NativeHandle;
  ipc?: boolean;
  wrapType?: string;
  _stdio?: UsedStream;
  socket?: NetSocket;
}

/** Vela: the option that starts the process of a Worker. */
export const kWorker: unique symbol = Symbol('kWorker') as typeof kWorker;

interface ChildSpawnOptions {
  [kWorker]?: boolean;
  file: string;
  args?: string[];
  cwd?: string | null;
  envPairs?: string[];
  stdio?: string | unknown[];
  serialization?: SerializationMode;
  detached?: boolean;
  uid?: number | null;
  gid?: number | null;
  windowsHide?: boolean;
  windowsVerbatimArguments?: boolean;
}

interface ChildProcess extends Closing {
  connected: boolean;
  killed: boolean;
  spawnfile: string | null;
  spawnargs: string[];
  pid: number | undefined;
  stdin: NetSocket | null;
  stdout: NetSocket | null;
  stderr: NetSocket | null;
  stdio: (NetSocket | null)[];
  channel?: Control | null;
  _handle: Process | null;
  spawn(options: ChildSpawnOptions): number;
  kill(signal?: string | number): boolean;
  ref(): void;
  unref(): void;
  // With a channel.
  send?: ChannelTarget['send'];
  _send?: ChannelTarget['_send'];
  disconnect?(): void;
  [SymbolDispose](): void;
}

interface ChildProcessConstructor {
  new (): ChildProcess;
  (this: ChildProcess): void;
  readonly prototype: ChildProcess;
}

/** What a handle is sent as, and what is made of it at the other end. `this` is the end's. */
interface HandleConversion {
  simultaneousAccepts?: boolean;
  send(
    this: ChannelTarget, message: InternalMessage, handle: object, options: SendOptions,
  ): NativeHandle | null | undefined;
  postSend?: typeof closeHandleAfterAck;
  got(
    this: ChannelTarget, message: InternalMessage, handle: NativeHandle, emit: (handle: object) => void,
  ): void;
}

type HandleType = 'net.Native' | 'net.Server' | 'net.BoundSocket' | 'net.Socket' | 'dgram.Native' | 'dgram.Socket';

// Store the handle after successfully sending it, so it can be closed when
// the NODE_HANDLE_ACK is received. If the handle could not be sent, just
// close it.
function closeHandleAfterAck(
  message: unknown,
  handle: NativeHandle | null | undefined,
  options: SendOptions,
  callback: SendCallback | undefined,
  target?: ChannelTarget,
): void {
  if (handle && !options.keepOpen) {
    if (target) {
      // There can only be one _pendingMessage as passing handles are
      // processed one at a time: handles are stored in _handleQueue while
      // waiting for the NODE_HANDLE_ACK of the current passing handle.
      assert(!target._pendingMessage);
      target._pendingMessage =
          { callback, message, handle, options, retransmissions: 0 };
    } else {
      handle.close();
    }
  }
}

// This object contain function to convert TCP objects to native handle objects
// and back again.
const handleConversion: Record<HandleType, HandleConversion> = {
  'net.Native': {
    simultaneousAccepts: true,

    send(message, handle, options) {
      return handle as NativeHandle;
    },

    got(message, handle, emit) {
      emit(handle);
    },
  },

  'net.Server': {
    simultaneousAccepts: true,

    send(message, server, options) {
      return (server as NetServer)._handle as NativeHandle | null;
    },

    got(message, handle, emit) {
      const server = new net.Server();
      server.listen(handle, () => {
        emit(server);
      });
    },
  },

  'net.BoundSocket': {
    simultaneousAccepts: true,

    send(message, given, options) {
      const boundSocket = given as InstanceType<typeof net.BoundSocket>;
      // Pipe (path) binds cannot be sent over the IPC channel.
      if (boundSocket.isPipe)
        throw new ERR_INVALID_HANDLE_TYPE();

      // Reuse the worker_threads transfer protocol: detaches the handle,
      // leaving the source in the adopted state, and throws if the bound
      // socket is not in a transferable state.
      return boundSocket[kTransfer]().data.handle;
    },

    postSend: closeHandleAfterAck,

    got(message, handle, emit) {
      const boundSocket = net._TransferredBoundSocket();
      boundSocket[kDeserialize]({ handle });
      emit(boundSocket);
    },
  },

  'net.Socket': {
    send(message, given, options) {
      const socket = given as NetSocket & { parser?: object | null; _httpMessage?: { detachSocket(socket: NetSocket): void } | null };
      if (!socket._handle)
        return;

      // If the socket was created by net.Server
      if (socket.server) {
        // The worker should keep track of the socket
        const key = message.key = socket.server._connectionKey!;

        const firstTime = !this[kChannelHandle]!.sockets.send[key];
        const socketList = getSendList(this, key);

        // The server should no longer expose a .connection property
        // and when asked to close it should query the socket status from
        // the workers
        if (firstTime) socket.server._setupWorker(socketList);

        // Act like socket is detached
        if (!options.keepOpen)
          socket.server._connections--;
      }

      const handle = socket._handle;

      // Remove handle from socket object, it will be closed when the socket
      // will be sent
      if (!options.keepOpen) {
        handle.onread = nop;
        socket._handle = null;
        socket.setTimeout(0);

        httpCommon ??= require('node:_http_common') as typeof import('node:_http_common');
        const { freeParser, HTTPParser } = httpCommon;

        // In case of an HTTP connection socket, release the associated
        // resources
        if (socket.parser && socket.parser instanceof HTTPParser) {
          freeParser(socket.parser as Parameters<typeof freeParser>[0], null, socket as Parameters<typeof freeParser>[2]);
          if (socket._httpMessage)
            socket._httpMessage.detachSocket(socket);
        }
      }

      return handle as NativeHandle;
    },

    postSend: closeHandleAfterAck,

    got(message, handle, emit) {
      const socket = new net.Socket({
        handle: handle,
        readable: true,
        writable: true,
      });

      // If the socket was created by net.Server we will track the socket
      if (message.key) {

        // Add socket to connections list
        const socketList = getReceiveList(this, message.key);
        socketList.add({
          socket: socket,
        });
      }

      emit(socket);
    },
  },

  // Vela: a socket of node:dgram has no handle of the system yet, so the message goes without
  // it, as Node sends one whose handle is gone.
  'dgram.Native': {
    simultaneousAccepts: false,

    send(message, handle, options) {
      return null;
    },

    got(message, handle, emit) {
      emit(handle);
    },
  },

  'dgram.Socket': {
    simultaneousAccepts: false,

    send(message, socket, options) {
      return null;
    },

    got(message, handle, emit) {
      emit(handle);
    },
  },
};

function stdioStringToArray(stdio: string, channel?: 'ipc'): unknown[] {
  const options: unknown[] = [];

  switch (stdio) {
    case 'ignore':
    case 'overlapped':
    case 'pipe': ArrayPrototypePush(options, stdio, stdio, stdio); break;
    case 'inherit': ArrayPrototypePush(options, 0, 1, 2); break;
    default:
      throw new ERR_INVALID_ARG_VALUE('stdio', stdio);
  }

  if (channel) ArrayPrototypePush(options, channel);

  return options;
}

const ChildProcess = function ChildProcess(this: ChildProcess): void {
  FunctionPrototypeCall(EventEmitter, this);

  this._closesNeeded = 1;
  this._closesGot = 0;
  this.connected = false;

  this.signalCode = null;
  this.exitCode = null;
  this.killed = false;
  this.spawnfile = null;

  this._handle = new Process();
  this._handle[owner_symbol] = this;

  this._handle.onexit = (exitCode, signalCode) => {
    if (signalCode) {
      this.signalCode = signalCode;
    } else {
      this.exitCode = exitCode;
    }

    if (this.stdin) {
      this.stdin.destroy();
    }

    this._handle!.close();
    this._handle = null;

    if (exitCode < 0) {
      const syscall = this.spawnfile ? 'spawn ' + this.spawnfile : 'spawn';
      const err: SpawnError = new ErrnoException(exitCode, syscall);

      if (this.spawnfile)
        err.path = this.spawnfile;

      err.spawnargs = ArrayPrototypeSlice(this.spawnargs, 1);
      this.emit('error', err);
    } else {
      this.emit('exit', this.exitCode, this.signalCode);
    }

    // If any of the stdio streams have not been touched,
    // then pull all the data through so that it can get the
    // eof and emit a 'close' event.
    // Do it on nextTick so that the user has one last chance
    // to consume the output, if for example they only want to
    // start reading the data once the process exits.
    process.nextTick(flushStdio, this);

    maybeClose(this);
  };
  if (childProcessChannel.hasSubscribers) {
    childProcessChannel.publish({
      process: this,
    });
  }
} as ChildProcessConstructor;
ObjectSetPrototypeOf(ChildProcess.prototype, EventEmitter.prototype);
ObjectSetPrototypeOf(ChildProcess, EventEmitter);

type SpawnError = ErrnoException & { path?: string; spawnargs?: string[] };


function flushStdio(subprocess: ChildProcess): void {
  const stdio: (NetSocket & { [kIsUsedAsStdio]?: boolean } | null)[] = subprocess.stdio;

  if (stdio == null) return;

  for (let i = 0; i < stdio.length; i++) {
    const stream = stdio[i];
    // TODO(addaleax): This doesn't necessarily account for all the ways in
    // which data can be read from a stream, e.g. being consumed on the
    // native layer directly as a StreamBase.
    if (!stream || !stream.readable || stream[kIsUsedAsStdio]) {
      continue;
    }
    stream.resume();
  }
}


function createSocket(pipe: NativeHandle | null, readable: boolean): NetSocket {
  return new net.Socket({ handle: pipe, readable });
}


function getHandleWrapType(stream: unknown): string | false {
  if (stream instanceof Pipe) return 'pipe';
  // Vela: a terminal is given by its descriptor until it has a `TTY`.
  if (stream instanceof TCP) return 'tcp';
  if (stream instanceof UDP) return 'udp';

  return false;
}

function closePendingHandle(target: ChannelTarget): void {
  target._pendingMessage!.handle.close();
  target._pendingMessage = null;
}


ChildProcess.prototype.spawn = function spawn(this: ChildProcess, options) {
  let i = 0;

  validateObject(options, 'options');

  // If no `stdio` option was given - use default
  const { stdio, ipc, ipcFd } = getValidStdio(options.stdio || 'pipe', false);
  options.stdio = stdio;


  validateOneOf(options.serialization, 'options.serialization',
                [undefined, 'json', 'advanced']);
  const serialization = options.serialization || 'json';

  if (ipc !== undefined) {
    // Let child process know about opened IPC channel
    if (options.envPairs === undefined)
      options.envPairs = [];
    else
      validateArray(options.envPairs, 'options.envPairs');

    ArrayPrototypePush(options.envPairs, `NODE_CHANNEL_FD=${ipcFd}`);
    ArrayPrototypePush(options.envPairs,
                       `NODE_CHANNEL_SERIALIZATION_MODE=${serialization}`);
  }

  validateString(options.file, 'options.file');
  this.spawnfile = options.file;

  if (options.args === undefined) {
    this.spawnargs = [];
  } else {
    validateArray(options.args, 'options.args');
    this.spawnargs = options.args;
  }

  if (childProcessSpawn.hasSubscribers) {
    childProcessSpawn.start.publish({ process: this, options });
  }

  let spawnFlags = 0;
  if (options.detached)
    spawnFlags |= processConstants.kProcessFlagDetached;
  if (options.windowsHide)
    spawnFlags |= processConstants.kProcessFlagWindowsHide;
  if (options.windowsVerbatimArguments)
    spawnFlags |= processConstants.kProcessFlagWindowsVerbatimArguments;

  const handle = this._handle!;
  const err = handle.spawn(
    options.file,
    options.args,
    options.cwd,
    options.envPairs,
    stdio,
    spawnFlags,
    options.uid,
    options.gid,
    options[kWorker],
  );

  // Run-time errors should emit an error, not throw an exception.
  if (err === UV_EACCES ||
      err === UV_EAGAIN ||
      err === UV_EMFILE ||
      err === UV_ENFILE ||
      err === UV_ENOENT) {
    if (childProcessSpawn.hasSubscribers) {
      childProcessSpawn.error.publish({
        process: this,
        error: new ErrnoException(err, 'spawn'),
      });
    }

    process.nextTick(onErrorNT, this, err);

    // There is no point in continuing when we've hit EMFILE or ENFILE
    // because we won't be able to set up the stdio file descriptors.
    if (err === UV_EMFILE || err === UV_ENFILE)
      return err;
  } else if (err) {
    // Close all opened fds on error
    for (i = 0; i < stdio.length; i++) {
      const stream = stdio[i];
      if (stream.type === 'pipe') {
        stream.handle!.close();
      }
    }

    handle.close();
    this._handle = null;

    if (childProcessSpawn.hasSubscribers) {
      childProcessSpawn.error.publish({
        process: this,
        error: new ErrnoException(err, 'spawn'),
      });
    }

    throw new ErrnoException(err, 'spawn');
  } else {
    if (childProcessSpawn.hasSubscribers) {
      childProcessSpawn.end.publish({ process: this });
    }

    process.nextTick(onSpawnNT, this);
  }

  this.pid = handle.pid;

  for (i = 0; i < stdio.length; i++) {
    const stream = stdio[i];
    if (stream.type === 'ignore') continue;

    if (stream.ipc) {
      this._closesNeeded++;
      continue;
    }

    // The stream is already cloned and piped, thus stop its readable side,
    // otherwise we might attempt to read from the stream when at the same time
    // the child process does.
    if (stream.type === 'wrap') {
      const used = stream._stdio!;
      stream.handle!.reading = false;
      stream.handle!.readStop();
      used.pause();
      used.readableFlowing = false;
      used._readableState.reading = false;
      used[kIsUsedAsStdio] = true;
      continue;
    }

    if (stream.handle) {
      stream.socket = createSocket(this.pid !== 0 ?
        stream.handle : null, i > 0);

      if (i > 0 && this.pid !== 0) {
        this._closesNeeded++;
        stream.socket.on('close', () => {
          maybeClose(this);
        });
      }
    }
  }

  this.stdin = stdio.length >= 1 && stdio[0].socket !== undefined ?
    stdio[0].socket : null;
  this.stdout = stdio.length >= 2 && stdio[1].socket !== undefined ?
    stdio[1].socket : null;
  this.stderr = stdio.length >= 3 && stdio[2].socket !== undefined ?
    stdio[2].socket : null;

  this.stdio = [];

  for (i = 0; i < stdio.length; i++)
    ArrayPrototypePush(this.stdio,
                       stdio[i].socket ?? null);

  // Add .send() method and start listening for IPC data
  if (ipc !== undefined) setupChannel(this, ipc, serialization);

  return err;
};


function onErrorNT(self: ChildProcess, err: number): void {
  self._handle!.onexit!(err, '');
}


function onSpawnNT(self: ChildProcess): void {
  self.emit('spawn');
}


ChildProcess.prototype.kill = function kill(this: ChildProcess, sig) {

  const signal = sig === 0 ? sig :
    convertToValidSignal(sig === undefined ? 'SIGTERM' : sig);

  if (this._handle) {
    const err = this._handle.kill(signal);
    if (err === 0) {
      /* Success. */
      this.killed = true;
      return true;
    }
    if (err === UV_ESRCH) {
      /* Already dead. */
    } else if (err === UV_EINVAL || err === UV_ENOSYS) {
      /* The underlying platform doesn't support this signal. */
      throw new ErrnoException(err, 'kill');
    } else {
      /* Other error, almost certainly EPERM. */
      this.emit('error', new ErrnoException(err, 'kill'));
    }
  }

  /* Kill didn't succeed. */
  return false;
};

ChildProcess.prototype[SymbolDispose] = function(this: ChildProcess) {
  if (!this.killed) {
    this.kill();
  }
};


ChildProcess.prototype.ref = function ref(this: ChildProcess) {
  if (this._handle) this._handle.ref();
};


ChildProcess.prototype.unref = function unref(this: ChildProcess) {
  if (this._handle) this._handle.unref();
};

type PendingEvent = [event: string, message: unknown, handle: object | undefined];

class Control extends EventEmitter {
  #channel: Channel;
  #refs = 0;
  #refExplicitlySet = false;
  [kPendingMessages]: PendingEvent[];

  constructor(channel: Channel) {
    super();
    this.#channel = channel;
    this[kPendingMessages] = [];
  }

  // The methods keeping track of the counter are being used to track the
  // listener count on the child process object as well as when writes are
  // in progress. Once the user has explicitly requested a certain state, these
  // methods become no-ops in order to not interfere with the user's intentions.
  refCounted(): void {
    if (++this.#refs === 1 && !this.#refExplicitlySet) {
      this.#channel.ref();
    }
  }

  unrefCounted(): void {
    if (--this.#refs === 0 && !this.#refExplicitlySet) {
      this.#channel.unref();
    }
  }

  ref(): void {
    this.#refExplicitlySet = true;
    this.#channel.ref();
  }

  unref(): void {
    this.#refExplicitlySet = true;
    this.#channel.unref();
  }

  get fd(): number | undefined {
    return this.#channel ? this.#channel.fd : undefined;
  }
}

let serialization: typeof import('node:internal/child_process/serialization') | undefined;
function setupChannel(end: object, pipe: Pipe, serializationMode: SerializationMode): Control {
  const target = end as ChannelTarget;
  const channel = pipe as Channel;
  const control = new Control(channel);
  target.channel = control;
  target[kChannelHandle] = channel;

  target._handleQueue = null;
  target._pendingMessage = null;

  serialization ??= require('node:internal/child_process/serialization') as typeof import('node:internal/child_process/serialization');
  const {
    initMessageChannel,
    parseChannelMessages,
    writeChannelMessage,
  } = serialization[serializationMode];

  let pendingHandle: NativeHandle | null = null;
  initMessageChannel(channel);
  channel.pendingHandle = null;
  channel.onread = function(arrayBuffer) {
    const recvHandle = channel.pendingHandle;
    channel.pendingHandle = null;
    if (arrayBuffer) {
      const nread = streamBaseState[kReadBytesOrError];
      const offset = streamBaseState[kArrayBufferOffset];
      const pool = new Uint8Array(arrayBuffer, offset, nread);
      if (recvHandle)
        pendingHandle = recvHandle as NativeHandle;

      for (const message of parseChannelMessages(channel, pool)) {
        // There will be at most one NODE_HANDLE message in every chunk we
        // read because SCM_RIGHTS messages don't get coalesced. Make sure
        // that we deliver the handle with the right message however.
        if (isInternal(message)) {
          if (message.cmd === 'NODE_HANDLE') {
            handleMessage(message, pendingHandle!, true);
            pendingHandle = null;
          } else {
            handleMessage(message, undefined, true);
          }
        } else {
          handleMessage(message, undefined, false);
        }
      }
    } else {
      channel.buffering = false;
      target.disconnect();
      channel.onread = nop;
      channel.close();
      target.channel = null;
      maybeClose(target as ChannelTarget & Closing);
    }
  };

  // Object where socket lists will live
  channel.sockets = { got: {}, send: {} };

  // Handlers will go through this
  target.on('internalMessage', function(this: ChannelTarget, message: InternalMessage, handle: NativeHandle | undefined) {
    // Once acknowledged - continue sending handles.
    if (message.cmd === 'NODE_HANDLE_ACK' ||
        message.cmd === 'NODE_HANDLE_NACK') {

      if (target._pendingMessage) {
        if (message.cmd === 'NODE_HANDLE_ACK') {
          closePendingHandle(target);
        } else if (target._pendingMessage.retransmissions++ ===
                   MAX_HANDLE_RETRANSMISSIONS) {
          closePendingHandle(target);
          process.emitWarning('Handle did not reach the receiving process ' +
                              'correctly', 'SentHandleNotReceivedWarning');
        }
      }

      assert(ArrayIsArray(target._handleQueue));
      const queue = target._handleQueue!;
      target._handleQueue = null;

      if (target._pendingMessage) {
        target._send(target._pendingMessage.message,
                     target._pendingMessage.handle,
                     target._pendingMessage.options,
                     target._pendingMessage.callback);
      }

      for (let i = 0; i < queue.length; i++) {
        const args = queue[i];
        target._send(args.message, args.handle, args.options, args.callback);
      }

      // Process a pending disconnect (if any).
      if (!target.connected && target.channel && !target._handleQueue)
        target._disconnect();

      return;
    }

    if (message.cmd !== 'NODE_HANDLE') return;

    // It is possible that the handle is not received because of some error on
    // ancillary data reception such as MSG_CTRUNC. In this case, report the
    // sender about it by sending a NODE_HANDLE_NACK message.
    if (!handle)
      return target._send({ cmd: 'NODE_HANDLE_NACK' }, null, true);

    // Acknowledge handle receival. Don't emit error events (for example if
    // the other side has disconnected) because this call to send() is not
    // initiated by the user and it shouldn't be fatal to be unable to ACK
    // a message.
    target._send({ cmd: 'NODE_HANDLE_ACK' }, null, true);

    const obj = handleConversion[message.type!];

    // Convert handle object
    FunctionPrototypeCall(obj.got, this, message, handle, (handle: object) => {
      handleMessage(message.msg, handle, isInternal(message.msg));
    });
  });

  target.on('newListener', function() {

    process.nextTick(() => {
      if (!target.channel || !target.listenerCount('message'))
        return;

      const messages = target.channel[kPendingMessages];
      const { length } = messages;
      if (!length) return;

      for (let i = 0; i < length; i++) {
        ReflectApply(target.emit, target, messages[i]);
      }

      target.channel[kPendingMessages] = [];
    });
  });

  target.send = function(this: ChannelTarget, message, handle, options, callback) {
    if (typeof handle === 'function') {
      callback = handle as SendCallback;
      handle = undefined;
      options = undefined;
    } else if (typeof options === 'function') {
      callback = options as SendCallback;
      options = undefined;
    } else if (options !== undefined) {
      validateObject(options, 'options');
    }

    options = { swallowErrors: false, ...options as SendOptions | undefined };

    if (this.connected) {
      return this._send(message, handle as object | null | undefined, options as SendOptions, callback);
    }
    const ex = new ERR_IPC_CHANNEL_CLOSED();
    if (typeof callback === 'function') {
      process.nextTick(callback, ex);
    } else {
      process.nextTick(() => this.emit('error', ex));
    }
    return false;
  };

  target._send = function(this: ChannelTarget, message, given, givenOptions, callback) {
    assert(this.connected || this.channel);

    if (message === undefined)
      throw new ERR_MISSING_ARGS('message');

    // Non-serializable messages should not reach the remote
    // end point; as any failure in the stringification there
    // will result in error message that is weakly consumable.
    // So perform a final check on message prior to sending.
    if (typeof message !== 'string' &&
        typeof message !== 'object' &&
        typeof message !== 'number' &&
        typeof message !== 'boolean') {
      throw new ERR_INVALID_ARG_TYPE(
        'message', ['string', 'object', 'number', 'boolean'], message);
    }

    // Support legacy function signature
    const options: SendOptions = typeof givenOptions === 'boolean' ?
      { swallowErrors: givenOptions } : givenOptions as SendOptions;

    let obj: HandleConversion | undefined;
    let handle: NativeHandle | null | undefined;

    // Package messages with a handle object
    if (given) {
      let type: HandleType;
      if (given instanceof net.Socket) {
        type = 'net.Socket';
      } else if (given instanceof net.Server) {
        type = 'net.Server';
      } else if (given instanceof net.BoundSocket) {
        type = 'net.BoundSocket';
      } else if (given instanceof TCP || given instanceof Pipe) {
        type = 'net.Native';
      } else if (given instanceof dgram.Socket) {
        type = 'dgram.Socket';
      } else if (given instanceof UDP) {
        type = 'dgram.Native';
      } else {
        throw new ERR_INVALID_HANDLE_TYPE();
      }

      // Queue-up message and handle if we haven't received ACK yet.
      if (this._handleQueue) {
        ArrayPrototypePush(this._handleQueue, {
          callback: callback,
          handle: given,
          options: options,
          message: message,
        });
        return this._handleQueue.length === 1;
      }

      // This message will be handled by an internalMessage event handler
      const packed: InternalMessage = {
        cmd: 'NODE_HANDLE',
        type,
        msg: message,
      };

      obj = handleConversion[type];

      // convert TCP object to native handle object
      handle = FunctionPrototypeCall(obj.send, target, packed, given, options);

      // If handle was sent twice, or it is impossible to get native handle
      // out of it - just send a text without the handle.
      if (handle)
        message = packed;
    } else if (this._handleQueue &&
               !(message && ((message as InternalMessage).cmd === 'NODE_HANDLE_ACK' ||
                             (message as InternalMessage).cmd === 'NODE_HANDLE_NACK'))) {
      // Queue request anyway to avoid out-of-order messages.
      ArrayPrototypePush(this._handleQueue, {
        callback: callback,
        handle: null,
        options: options,
        message: message,
      });
      return this._handleQueue.length === 1;
    }

    const req = new WriteWrap();

    const err = writeChannelMessage(channel, req, message, handle);
    const wasAsyncWrite = streamBaseState[kLastWriteWasAsync];

    if (err === 0) {
      if (handle) {
        this._handleQueue ||= [];
        if (obj?.postSend)
          obj.postSend(message, handle, options, callback, target);
      }

      if (wasAsyncWrite) {
        req.oncomplete = () => {
          control.unrefCounted();
          if (typeof callback === 'function')
            callback(null);
        };
        control.refCounted();
      } else if (typeof callback === 'function') {
        process.nextTick(callback, null);
      }
    } else {
      // Cleanup handle on error
      if (obj?.postSend)
        obj.postSend(message, handle, options, callback);

      if (!options.swallowErrors) {
        const ex = new ErrnoException(err, 'write');
        if (typeof callback === 'function') {
          process.nextTick(callback, ex);
        } else {
          process.nextTick(() => this.emit('error', ex));
        }
      }
    }

    /* If the primary is > 2 read() calls behind, please stop sending. */
    return channel.writeQueueSize < (65536 * 2);
  };

  // Connected will be set to false immediately when a disconnect() is
  // requested, even though the channel might still be alive internally to
  // process queued messages. The three states are distinguished as follows:
  // - disconnect() never requested: channel is not null and connected
  //   is true
  // - disconnect() requested, messages in the queue: channel is not null
  //   and connected is false
  // - disconnect() requested, channel actually disconnected: channel is
  //   null and connected is false
  target.connected = true;

  target.disconnect = function(this: ChannelTarget) {
    if (!this.connected) {
      this.emit('error', new ERR_IPC_DISCONNECTED());
      return;
    }

    // Do not allow any new messages to be written.
    this.connected = false;

    // If there are no queued messages, disconnect immediately. Otherwise,
    // postpone the disconnect so that it happens internally after the
    // queue is flushed.
    if (!this._handleQueue)
      this._disconnect();
  };

  target._disconnect = function(this: ChannelTarget) {
    assert(this.channel);

    // This marks the fact that the channel is actually disconnected.
    this.channel = null;
    this[kChannelHandle] = null;

    if (this._pendingMessage)
      closePendingHandle(this);

    let fired = false;
    function finish(): void {
      if (fired) return;
      fired = true;

      channel.close();
      target.emit('disconnect');
    }

    // If a message is being read, then wait for it to complete.
    if (channel.buffering) {
      this.once('message', finish);
      this.once('internalMessage', finish);

      return;
    }

    process.nextTick(finish);
  };

  function emit(event: string, message: unknown, handle: object | undefined): void {
    if ('internalMessage' === event || target.listenerCount('message')) {
      target.emit(event, message, handle);
      return;
    }

    ArrayPrototypePush(
      target.channel![kPendingMessages],
      [event, message, handle],
    );
  }

  function handleMessage(message: unknown, handle: object | undefined, internal: boolean): void {
    if (!target.channel)
      return;

    const eventName = (internal ? 'internalMessage' : 'message');

    process.nextTick(emit, eventName, message, handle);
  }

  channel.readStart();
  return control;
}

const INTERNAL_PREFIX = 'NODE_';
function isInternal(message: unknown): message is InternalMessage {
  if (message === null || typeof message !== 'object') return false;
  const { cmd } = message as { cmd?: unknown };
  return (typeof cmd === 'string' &&
          cmd.length > INTERNAL_PREFIX.length &&
          StringPrototypeSlice(cmd, 0, INTERNAL_PREFIX.length) ===
            INTERNAL_PREFIX);
}

const nop = FunctionPrototype as () => void;

interface ValidStdio {
  stdio: ChildStdio[];
  ipc: Pipe | undefined;
  ipcFd: number | undefined;
}

function getValidStdio(given: unknown, sync: boolean): ValidStdio {
  let ipc: Pipe | undefined;
  let ipcFd: number | undefined;

  // Replace shortcut with an array
  let entries: unknown[];
  if (typeof given === 'string') {
    entries = stdioStringToArray(given);
  } else if (!ArrayIsArray(given)) {
    throw new ERR_INVALID_ARG_VALUE('stdio', given);
  } else {
    entries = given;
  }

  // At least 3 stdio will be created
  // Don't concat() a new Array() because it would be sparse, and
  // stdio.reduce() would skip the sparse elements of stdio.
  // See https://stackoverflow.com/a/5501711/3561
  while (entries.length < 3) ArrayPrototypePush(entries, undefined);

  // Translate stdio into C++-readable form
  // (i.e. PipeWraps or fds)
  const stdio = ArrayPrototypeReduce(entries, (acc: ChildStdio[], entry: unknown, i: number) => {
    function cleanup(): void {
      for (let i = 0; i < acc.length; i++) {
        if (acc[i].type === 'pipe' && acc[i].handle)
          acc[i].handle!.close();
      }
    }

    // Defaults
    const stdio = entry ?? (i < 3 ? 'pipe' : 'ignore');
    // What it is when it has a handle or a descriptor.
    const stream = stdio as UsedStream;

    if (stdio === 'ignore') {
      ArrayPrototypePush(acc, { type: 'ignore' });
    } else if (stdio === 'pipe' || stdio === 'overlapped' ||
               (typeof stdio === 'number' && stdio < 0)) {
      const a: ChildStdio = {
        type: stdio === 'overlapped' ? 'overlapped' : 'pipe',
        readable: i === 0,
        writable: i !== 0,
      };

      if (!sync)
        a.handle = new Pipe(PipeConstants.SOCKET);

      ArrayPrototypePush(acc, a);
    } else if (stdio === 'ipc') {
      if (sync || ipc !== undefined) {
        // Cleanup previously created pipes
        cleanup();
        if (!sync)
          throw new ERR_IPC_ONE_PIPE();
        else
          throw new ERR_IPC_SYNC_FORK();
      }

      ipc = new Pipe(PipeConstants.IPC);
      ipcFd = i;

      ArrayPrototypePush(acc, {
        type: 'pipe',
        handle: ipc,
        ipc: true,
      });
    } else if (stdio === 'inherit') {
      ArrayPrototypePush(acc, {
        type: 'inherit',
        fd: i,
      });
    } else if (typeof stdio === 'number' || typeof stream.fd === 'number') {
      ArrayPrototypePush(acc, {
        type: 'fd',
        fd: typeof stdio === 'number' ? stdio : stream.fd,
      });
    } else if (getHandleWrapType(stdio) || getHandleWrapType(stream.handle) ||
               getHandleWrapType(stream._handle)) {
      const handle = getHandleWrapType(stdio) ?
        stdio :
        getHandleWrapType(stream.handle) ? stream.handle : stream._handle;

      ArrayPrototypePush(acc, {
        type: 'wrap',
        wrapType: getHandleWrapType(handle) as string,
        handle: handle as NativeHandle,
        _stdio: stream,
      });
    } else if (isArrayBufferView(stdio) || typeof stdio === 'string') {
      if (!sync) {
        cleanup();
        throw new ERR_INVALID_SYNC_FORK_INPUT(inspect(stdio));
      }
    } else {
      // Cleanup
      cleanup();
      throw new ERR_INVALID_ARG_VALUE('stdio', stdio);
    }

    return acc;
  }, []) as ChildStdio[];

  return { stdio, ipc, ipcFd };
}


// Vela: Node's `getSocketList`, one for each type.
function getSendList(worker: ChannelTarget, key: string): SocketListSend {
  return worker[kChannelHandle]!.sockets.send[key] ??= new SocketListSend(worker, key);
}

function getReceiveList(worker: ChannelTarget, key: string): SocketListReceive {
  return worker[kChannelHandle]!.sockets.got[key] ??= new SocketListReceive(worker, key);
}


function maybeClose(subprocess: Closing): void {
  subprocess._closesGot++;

  if (subprocess._closesGot === subprocess._closesNeeded) {
    subprocess.emit('close', subprocess.exitCode, subprocess.signalCode);
  }
}

interface SpawnSyncOptions extends SpawnSyncBindingOptions {
  encoding?: string | null;
}

function spawnSync(options: SpawnSyncOptions): SpawnSyncResult {
  const result = spawnSyncBinding(options);

  if (result.output && options.encoding && options.encoding !== 'buffer') {
    for (let i = 0; i < result.output.length; i++) {
      if (!result.output[i])
        continue;
      result.output[i] = (result.output[i] as Buffer).toString(options.encoding);
    }
  }

  result.stdout = result.output?.[1];
  result.stderr = result.output?.[2];

  if (result.error) {
    const err: SpawnError = new ErrnoException(result.error as number, 'spawnSync ' + options.file);
    result.error = err;
    err.path = options.file;
    err.spawnargs = ArrayPrototypeSlice(options.args, 1);
  }

  return result;
}

const childProcessInternal = {
  ChildProcess,
  kChannelHandle,
  setupChannel,
  getValidStdio,
  stdioStringToArray,
  spawnSync,
};

export default childProcessInternal;
export {
  ChildProcess,
  kChannelHandle,
  setupChannel,
  getValidStdio,
  stdioStringToArray,
  spawnSync,
  childProcessInternal as 'module.exports',
};
export type { ChildSpawnOptions, ChildStdio, SerializationMode, SpawnSyncOptions, SpawnSyncResult };
