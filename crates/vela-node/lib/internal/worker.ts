// Ported from Node.js v26.12.1, lib/internal/worker.js (MIT: see crates/vela-node/LICENSE).

import dc from 'node:diagnostics_channel';
import EventEmitter from 'node:events';
import { spawn, type ChildProcess } from 'node:child_process';
import { kWorker } from 'node:internal/child_process';
import { checkWorker } from 'vela:node/permission';
import {
  ASK_REPORT,
  ASK_SNAPSHOT,
  ASK_STATISTICS,
  asFrame,
  drainFrames,
  childExecArgv,
  FRAME_ANSWER,
  FRAME_CLOSE,
  FRAME_ERROR,
  FRAME_HEAD,
  FRAME_MESSAGE,
  FRAME_ONLINE,
  FRAME_OUTPUT,
  FRAME_PORT_CLOSE,
  FRAME_PORT_MESSAGE,
  FRAME_UNCOMPILED,
  FrameSplitter,
  startupNodeOptions,
  told,
  ownEnvironment,
  workerHooks,
} from 'node:internal/channel';
import { deserializeError, serializeError } from 'node:internal/error_serdes';
import { tmpdir } from 'node:os';
import type { Socket } from 'node:net';
import pathModule from 'node:path';
import { Readable, type ReadableInstance as ReadableStream, type WritableInstance as Writable } from 'node:stream';
import { fileURLToPath, isURL, pathToFileURL } from 'node:internal/url';
import { codes } from 'node:internal/errors';
import {
  closeMessagePort,
  createPort,
  isMessagePort,
  type MessagePort,
  messagePortSink,
  type PortSink,
  type RemoteEnd,
  sendPortAway,
} from 'node:internal/worker/io';
import {
  destroyNativeResource,
  newNativeResource,
  type NativeResource,
} from 'node:internal/async_hooks';
import { setImmediate } from 'node:timers';
import { createKey, cryptoKeyParts, isCryptoKey, type CryptoKeyParts } from 'node:internal/crypto/cryptokey';
import type { KeyParts } from 'node:internal/crypto/keys';
import { DOMException, isDOMException, messaging_transfer_symbol } from 'node:internal/per_context/domexception';
import { Deserializer, kIsHostObject, kReceiveShared, Serializer } from 'node:internal/serdes';
import { receiveShared, sendShared } from 'node:internal/atomics';
import type { HeapSnapshotOptions } from 'node:internal/heap_utils';
import { cloneMessage } from 'node:internal/structured_clone';
import { internalEventLoopUtilization, type EventLoopUtilization } from 'node:internal/perf/event_loop_utilization';
import { validateArray, validateNumber, validateObject, validateString, validateStringArray } from 'node:internal/validators';
import { directory, joinDirectory } from 'vela:node/shared';
import { answerParent, ask, closeChannel, endChannel, give, isClosed, isWorker, openChannel, post, take } from 'vela:node/worker_start';
import { allowNativesSyntax, endWith, pid, ppid, processCpuUsage, removeLoopFile, shareLoop, unwatchLoop, watchedLoop, watchLoop } from 'vela:node/process';

const {
  ArrayBufferIsView,
  ArrayIsArray,
  ArrayPrototypeIncludes,
  ArrayPrototypeIndexOf,
  ArrayPrototypeMap,
  ArrayPrototypePush,
  ArrayPrototypeShift,
  ArrayPrototypeUnshift,
  Error,
  JSONParse,
  JSONStringify,
  Number,
  NumberMAX_SAFE_INTEGER,
  ObjectAssign,
  ObjectDefineProperty,
  ObjectEntries,
  ObjectKeys,
  Promise,
  PromisePrototypeThen,
  PromiseReject,
  PromiseResolve,
  ReflectApply,
  SyntaxError,
  RegExpPrototypeExec,
  SafeArrayIterator,
  SafeMap,
  String,
  StringPrototypeTrim,
  Symbol,
  SymbolFor,
  TypeError,
  Uint8Array,
  Int32Array,
  DateNow,
} = primordials;

const {
  ERR_INVALID_ARG_TYPE,
  ERR_INVALID_ARG_VALUE,
  ERR_WORKER_INIT_FAILED,
  ERR_WORKER_NOT_RUNNING,
  ERR_WORKER_PATH,
} = codes;

export const SHARE_ENV = SymbolFor('nodejs.worker_threads.SHARE_ENV');

const envThreadId = told.__VELA_WORKER_THREAD_ID;
export const isMainThread = !envThreadId;
export const threadId = envThreadId ? Number(envThreadId) : 0;
export const isInternalThread = told.__VELA_HOOKS_WORKER !== undefined;
export const threadName: string = told.__VELA_WORKER_NAME ?? '';
/** Of a worker that `globalThis.Worker` started: its script, and the text of one that is no file. */
export interface WebWorkerData { url: string; name: string; type: string; source?: string }
export const webWorkerData = told.__VELA_WEB_WORKER === undefined ? undefined : JSONParse(told.__VELA_WEB_WORKER) as WebWorkerData;
export const resourceLimits: Record<string, number> = {};

// Which object of Node's own a message has: before what is written of it.
const HOST_EXCEPTION = 0;
const HOST_KEY_OBJECT = 1;
const HOST_CRYPTO_KEY = 2;
const HOST_CERTIFICATE = 3;
const HOST_PORT = 4;

/** Loaded with the first key in a message: most programs send none. */
const keys = () => require('node:internal/crypto/keys') as typeof import('node:internal/crypto/keys');
const certificates = () => require('node:internal/crypto/x509') as typeof import('node:internal/crypto/x509');

/** Writes messages as node_messaging.cc does. */
class MessageSerializer extends Serializer {
  /** What the sender lists to be moved. */
  transferred: readonly unknown[] = [];
  /** The channel it is written for. */
  links: PortLinks | undefined;
  /** What `sendShared` gave for the shared buffers, which are written as their places here. */
  shared: number[] = [];
  /** The ports that went across already, and their numbers. */
  #given: MessagePort[] = [];
  #numbers: number[] = [];

  /** The number of `port`, which goes across. */
  give(port: MessagePort, links: PortLinks): number {
    let at = ArrayPrototypeIndexOf(this.#given, port);
    if (at === -1) {
      at = ArrayPrototypePush(this.#given, port) - 1;
      ArrayPrototypePush(this.#numbers, links.give(port));
    }
    return this.#numbers[at];
  }

  override _writeHostObject(object: object): void {
    if (isDOMException(object)) {
      this.writeUint32(HOST_EXCEPTION);
      this.writeValue([object.name, object.message, object.stack]);
      return;
    }
    if (isCryptoKey(object)) {
      this.writeUint32(HOST_CRYPTO_KEY);
      this.writeValue(cryptoKeyParts(object));
      return;
    }
    const { getKeyObjectHandle, isKeyObject, keyObjectOf } = keys();
    if (isKeyObject(object)) {
      this.writeUint32(HOST_KEY_OBJECT);
      this.writeValue(getKeyObjectHandle(keyObjectOf(getKeyObjectHandle(object))));
      return;
    }
    const { certificateChain, isX509Certificate } = certificates();
    if (isX509Certificate(object)) {
      this.writeUint32(HOST_CERTIFICATE);
      this.writeValue(certificateChain(object));
      return;
    }
    if (ArrayPrototypeIncludes(this.transferred, object)) {
      if (this.links !== undefined && isMessagePort(object)) {
        this.writeUint32(HOST_PORT);
        this.writeUint32(this.give(object, this.links));
        return;
      }
      // Vela: a worker is a process, which nothing moves to: it gets the reason instead.
      this.writeUint32(HOST_EXCEPTION);
      this.writeValue(['DataCloneError', 'Vela cannot transfer this object to a worker', undefined]);
      return;
    }
    throw new DOMException(
      (object as { [messaging_transfer_symbol]?: unknown })[messaging_transfer_symbol] === undefined ?
        'Cannot clone object of unsupported type.' :
        'Object that needs transfer was found in message but not listed in transferList',
      'DataCloneError');
  }
}
MessageSerializer.prototype._getDataCloneError = (message) => new DOMException(message, 'DataCloneError');
MessageSerializer.prototype._getSharedArrayBufferId = function(this: MessageSerializer, buffer) {
  const id = sendShared(buffer);
  if (id === undefined) throw new DOMException('#<SharedArrayBuffer> could not be cloned.', 'DataCloneError');
  return ArrayPrototypePush(this.shared, id) - 1;
};
MessageSerializer.prototype[kIsHostObject] = isDOMException;

class MessageDeserializer extends Deserializer {
  shared: number[] = [];
  links: PortLinks | undefined;
  #taken = new SafeMap<number, MessagePort>();

  /** The port that came as `id`. */
  take(id: number, links: PortLinks): MessagePort {
    let port = this.#taken.get(id);
    if (port === undefined) {
      port = links.take(id);
      this.#taken.set(id, port);
    }
    return port;
  }

  override _readHostObject(): object {
    const kind = this.readUint32();
    if (kind === HOST_KEY_OBJECT) return keys().keyObjectOf(this.readValue() as KeyParts);
    if (kind === HOST_CRYPTO_KEY) {
      // What asks whether a value is a key asks that module.
      keys();
      return createKey(...this.readValue() as CryptoKeyParts);
    }
    if (kind === HOST_CERTIFICATE) return certificates().certificateOf(this.readValue() as Uint8Array[]);
    if (kind === HOST_PORT && this.links !== undefined) {
      return this.take(this.readUint32(), this.links);
    }
    const { 0: name, 1: message, 2: stack } = this.readValue() as [string, string, string];
    const exception = new DOMException(message, name);
    ObjectDefineProperty(exception, 'stack', { __proto__: null, value: stack, writable: true, enumerable: false, configurable: true });
    return exception;
  }
}
MessageDeserializer.prototype[kReceiveShared] = function(this: MessageDeserializer, place) {
  return receiveShared(this.shared[place]);
};

const noHead = Buffer.alloc(0);
const frameHead = Buffer.alloc(FRAME_HEAD);

/** The error in a `FRAME_UNCOMPILED`. */
function uncompiledError(body: Buffer): Error {
  const { 0: name, 1: message, 2: stack, 3: code, 4: url } =
    JSONParse(body.toString('utf8')) as [name: string, message: string, stack: string, code: string | null, url: string | null];
  const made: Error & { code?: string; url?: string } =
    name === 'SyntaxError' ? new SyntaxError(message) : name === 'TypeError' ? new TypeError(message) : new Error(message);
  made.stack = stack;
  if (code !== null) made.code = code;
  if (url !== null) made.url = url;
  return made;
}

/** `head` and a value as bytes, cloned as `postMessage` clones: the value, then the number of each port
 * that goes with it, in it or not, and how many those are, then the same of what `sendShared` gave for its
 * shared buffers. */
const serializeMessage = (value: unknown, head: Buffer, transferred?: readonly unknown[], links?: PortLinks): Buffer => {
  const serializer = new MessageSerializer();
  if (transferred !== undefined) serializer.transferred = transferred;
  serializer.links = links;
  serializer.writeRawBytes(head);
  serializer.writeHeader();
  serializer.writeValue(value);
  let count = 0;
  if (transferred !== undefined && links !== undefined) {
    for (let i = 0; i < transferred.length; i++) {
      const port = transferred[i];
      if (!isMessagePort(port)) continue;
      serializer.writeDouble(serializer.give(port, links));
      count++;
    }
  }
  serializer.writeDouble(count);
  const { shared } = serializer;
  for (let i = 0; i < shared.length; i++) serializer.writeDouble(shared[i]);
  serializer.writeDouble(shared.length);
  return serializer.releaseBuffer();
};
const deserializeMessage = (bytes: Buffer, links?: PortLinks): { value: unknown; ports: MessagePort[] } => {
  let at = bytes.length - 8;
  const shared: number[] = [];
  for (let left = bytes.readDoubleLE(at); left > 0; left--) {
    at -= 8;
    ArrayPrototypeUnshift(shared, bytes.readDoubleLE(at));
  }
  at -= 8;
  const given: number[] = [];
  for (let left = bytes.readDoubleLE(at); left > 0; left--) {
    at -= 8;
    ArrayPrototypeUnshift(given, bytes.readDoubleLE(at));
  }
  // Only the value: after a buffer the reader looks for a view of it, and a number may look like one.
  const deserializer = new MessageDeserializer(bytes.subarray(0, at));
  deserializer.shared = shared;
  const ports: MessagePort[] = [];
  if (links !== undefined) {
    for (let i = 0; i < given.length; i++) ArrayPrototypePush(ports, deserializer.take(given[i], links));
  }
  deserializer.links = links;
  deserializer.readHeader();
  return { value: deserializer.readValue(), ports };
};

/** Takes what `transfer` lists out of `value`, as a port's `postMessage` does: what is sent, and what
 * of it moves. */
const detach = (value: unknown, transfer: unknown): { value: unknown; moved: readonly unknown[] } => {
  const listed = ArrayIsArray(transfer) ? transfer : (transfer as { transfer?: unknown } | null | undefined)?.transfer;
  if (!ArrayIsArray(listed) || listed.length === 0) return { value, moved: [] };
  const { message, ports, hosts } = cloneMessage(value, listed);
  return { value: message, moved: [...new SafeArrayIterator<unknown>(ports), ...new SafeArrayIterator<unknown>(hosts)] };
};

const portHead = (id: number): Buffer => {
  const head = Buffer.alloc(FRAME_HEAD + 4);
  head.writeUInt32LE(id, FRAME_HEAD);
  return head;
};

/** The ports whose other end is across a channel: each has a number that both its sides know. */
class PortLinks {
  #sinks = new SafeMap<number, PortSink>();
  #next: number;
  #write: ((frame: Buffer) => void) | null = null;
  // Frames that go once the message with their port has, or once there is a channel.
  #held: Buffer[] = [];
  #writing = 0;
  #receive: () => void;
  #drain: () => void;
  /** Runs when no port is left. */
  onEmpty: (() => void) | undefined;

  /** The parent numbers its ports from 1 and the worker from 2, by twos. */
  constructor(first: number, receive: () => void, drain: () => void) {
    this.#next = first;
    this.#receive = receive;
    this.#drain = drain;
  }

  get size(): number {
    return this.#sinks.size;
  }

  /** The channel is there. */
  open(write: (frame: Buffer) => void): void {
    this.#write = write;
    this.#flush();
  }

  /** Sends `value` as a frame of `kind` that starts with `head`. */
  post(kind: number, head: Buffer, value: unknown, moved: readonly unknown[]): void {
    this.#writing++;
    let frame: Buffer;
    try {
      frame = asFrame(kind, serializeMessage(value, head, moved, this));
    } finally {
      this.#writing--;
    }
    // Before what waits: this may be the message its port goes with.
    if (this.#write !== null && this.#writing === 0) this.#write(frame);
    else ArrayPrototypePush(this.#held, frame);
    this.#flush();
  }

  #send(frame: Buffer): void {
    ArrayPrototypePush(this.#held, frame);
    this.#flush();
  }

  #flush(): void {
    if (this.#write === null || this.#writing > 0) return;
    const held = this.#held;
    this.#held = [];
    for (let i = 0; i < held.length; i++) this.#write(held[i]);
  }

  #link(id: number): RemoteEnd {
    return {
      send: (value, moved) => {
        if (this.#sinks.has(id)) this.post(FRAME_PORT_MESSAGE, portHead(id), value, moved);
      },
      receive: this.#receive,
      drain: this.#drain,
      close: () => {
        if (!this.#sinks.has(id)) return;
        this.#send(asFrame(FRAME_PORT_CLOSE, portHead(id)));
        this.#remove(id);
      },
      redirect: (sink) => {
        if (this.#sinks.has(id)) this.#sinks.set(id, sink);
      },
    };
  }

  #remove(id: number): void {
    this.#sinks.delete(id);
    if (this.#sinks.size === 0) this.onEmpty?.();
  }

  /** `port` goes across: its number. */
  give(port: MessagePort): number {
    const id = this.#next;
    this.#next += 2;
    this.#sinks.set(id, { message() {}, closed() {} });
    const link = this.#link(id);
    link.redirect?.(sendPortAway(port, link));
    return id;
  }

  /** The port that came as `id`. */
  take(id: number): MessagePort {
    const port = createPort(this.#link(id));
    this.#sinks.set(id, messagePortSink(port));
    return port;
  }

  /** Takes a frame that is for a port; false for another. */
  frame(kind: number, body: Buffer): boolean {
    if (kind !== FRAME_PORT_MESSAGE && kind !== FRAME_PORT_CLOSE) return false;
    const id = body.readUInt32LE(0);
    const sink = this.#sinks.get(id);
    if (sink === undefined) return true;
    if (kind === FRAME_PORT_CLOSE) {
      this.#remove(id);
      sink.closed();
    } else {
      const { value, ports } = deserializeMessage(body.subarray(4), this);
      sink.message(value, ports);
    }
    return true;
  }

  /** The other side is gone. */
  end(): void {
    const sinks = this.#sinks;
    this.#sinks = new SafeMap();
    this.#write = null;
    this.#held = [];
    sinks.forEach((sink) => sink.closed());
  }
}

/** Reads what the parent sends on the worker's channel, once told to start. */
class ParentFrames {
  #frames: FrameSplitter;
  #onEnd: () => void;
  #started = false;

  /** `onEnd` hears that the parent closed its end. */
  constructor(onFrame: (kind: number, body: Buffer) => void, onEnd: () => void) {
    this.#frames = new FrameSplitter(onFrame);
    this.#onEnd = onEnd;
  }

  start(): void {
    if (this.#started) return;
    this.#started = true;
    const { Socket } = require('node:net') as typeof import('node:net');
    const socket = new Socket({ fd: Number(told.__VELA_CHANNEL_FD), readable: true, writable: false });
    socket.on('data', (chunk: Buffer) => this.#frames.push(chunk));
    socket.on('end', this.#onEnd);
    socket.on('error', this.#onEnd);
    // The ports keep the thread running, not the read.
    socket.unref();
  }

  /** Reads what is there, without waiting. */
  drain(): void {
    drainFrames(Number(told.__VELA_CHANNEL_FD), 0, this.#frames);
  }
}

let parentFrames: ParentFrames | undefined;
/** The ports between this worker and its parent. */
const parentLinks = new PortLinks(2, () => parentFrames?.start(), () => parentFrames?.drain());

/** What the parent gave this worker: `workerData` (0) or the environment data (1). */
const takeGiven = (which: number): unknown => {
  const bytes = take(which);
  if (bytes === undefined) return undefined;
  return deserializeMessage(Buffer.from(bytes.buffer, bytes.byteOffset, bytes.byteLength), parentLinks).value;
};

if (told.__VELA_SHARED !== undefined) joinDirectory(told.__VELA_SHARED);

const givenData = takeGiven(0);
export const workerData: unknown = givenData === undefined ? null : givenData;

const environmentData = new SafeMap<unknown, unknown>();
const environment = takeGiven(1) as
  [entries: Array<[unknown, unknown]>, mainThreadPort: MessagePort | undefined, lastThreadId: Int32Array] | undefined;
const entries = environment?.[0];
if (entries !== undefined) {
  for (let i = 0; i < entries.length; i++) {
    environmentData.set(entries[i][0], entries[i][1]);
  }
}

export function getEnvironmentData(key: unknown): unknown {
  return environmentData.get(key);
}

export function setEnvironmentData(key: unknown, value?: unknown): void {
  if (value === undefined) {
    environmentData.delete(key);
  } else {
    environmentData.set(key, value);
  }
}

export function assignEnvironmentData(data: Map<unknown, unknown> | undefined): void {
  if (data === undefined) return;
  data.forEach((value, key) => {
    environmentData.set(key, value);
  });
}

let activeParentPort: MessagePort | null = null;
if (!isMainThread) {
  const files: string[] = [];
  if (told.__VELA_WORKER_LOOP !== undefined) ArrayPrototypePush(files, told.__VELA_WORKER_LOOP);
  // What the program's threads share is under the first one's directory, which goes with it.
  if (told.__VELA_SHARED !== undefined && told.__VELA_WORKER_PARENT === told.__VELA_PID) {
    ArrayPrototypePush(files, told.__VELA_SHARED);
  }
  endWith(Number(told.__VELA_WORKER_PARENT), files);
  if (told.__VELA_WORKER_LOOP !== undefined) shareLoop(told.__VELA_WORKER_LOOP);
  // Each write reaches the parent as a chunk of its own, as Node's worker stdio does over
  // its message port; a pipe alone would join two written close together.
  const channel = openChannel(Number(told.__VELA_CHANNEL_FD));
  const writeFrame = (frame: Buffer): void => post(channel, 0, frame);
  const rawWrite = process.stdout.write;
  process.stdout.write = function write(chunk: unknown, encoding?: unknown, callback?: unknown): boolean {
    const done = typeof encoding === 'function' ? encoding : callback;
    const bytes = typeof chunk === 'string'
      ? Buffer.from(chunk, typeof encoding === 'string' ? encoding : 'utf8')
      : ArrayBufferIsView(chunk) ? Buffer.from(chunk.buffer, chunk.byteOffset, chunk.byteLength) : undefined;
    // Not something a stream takes: its own error.
    if (bytes === undefined) return ReflectApply(rawWrite, process.stdout, [chunk, encoding, callback]) as boolean;
    // What the stream does but for writing: it refuses when it has ended, and calls back.
    if (!ReflectApply(rawWrite, process.stdout, ['', done])) return false;
    const frame = Buffer.allocUnsafe(FRAME_HEAD + bytes.length);
    bytes.copy(frame, FRAME_HEAD);
    writeFrame(asFrame(FRAME_OUTPUT, frame));
    return true;
  } as typeof process.stdout.write;
  const frames = new ParentFrames((kind, body) => {
    if (parentLinks.frame(kind, body) || kind !== FRAME_MESSAGE) return;
    const { value, ports } = deserializeMessage(body, parentLinks);
    messagePortSink(port).message(value, ports);
  }, () => {
    closeMessagePort(port);
    parentLinks.end();
  });
  parentFrames = frames;
  parentLinks.open(writeFrame);
  const port = createPort({
    send(value, moved) {
      parentLinks.post(FRAME_MESSAGE, frameHead, value, moved);
    },
    receive() {
      frames.start();
    },
    drain() {
      frames.drain();
    },
    close() {
      writeFrame(asFrame(FRAME_CLOSE, Buffer.alloc(FRAME_HEAD)));
    },
  });
  activeParentPort = port;
  workerHooks.reportError = (error) => {
    writeFrame(asFrame(FRAME_ERROR, Buffer.concat([frameHead, serializeError(error)])));
  };
  const answer = (bit: number, text: Uint8Array): void => {
    const frame = Buffer.allocUnsafe(FRAME_HEAD + 1 + text.length);
    frame[FRAME_HEAD] = bit;
    frame.set(text, FRAME_HEAD + 1);
    writeFrame(asFrame(FRAME_ANSWER, frame));
  };
  // `places` are where the script is that runs, if one does.
  answerParent((asked: number, places?: string[]) => {
    if (asked & ASK_REPORT) {
      const { giveSubreport } = require('node:internal/process/report') as typeof import('node:internal/process/report');
      giveSubreport(asked, told.__VELA_WORKER_NAME ?? '', places);
    }
    for (let numbers = 0; numbers < 2; numbers++) {
      if ((asked & (ASK_SNAPSHOT << numbers)) === 0) continue;
      const { takeHeapSnapshot } = require('vela:node/heap_utils') as typeof import('vela:node/heap_utils');
      answer(ASK_SNAPSHOT << numbers, takeHeapSnapshot(new Uint8Array([0, numbers])));
    }
    if (asked & ASK_STATISTICS) {
      const { getHeapStatistics } = require('node:v8') as typeof import('node:v8');
      answer(ASK_STATISTICS, Buffer.from(JSONStringify(getHeapStatistics())));
    }
  });
  const mainThreadPort = environment?.[1];
  if (environment !== undefined && mainThreadPort !== undefined) {
    (require('node:internal/worker/messaging') as typeof import('node:internal/worker/messaging')).setupMainThreadPort(mainThreadPort, environment[2]);
  }
  writeFrame(asFrame(FRAME_ONLINE, Buffer.alloc(FRAME_HEAD)));
}
export const parentPort: MessagePort | null = activeParentPort;

// Vela: each process numbers its own, after itself.
// What all of the program's threads count up, which are processes, so it is in memory they share,
// made with the first worker: the last number given to a thread, and the posts to a
// `BroadcastChannel` (`messaging.ts`).
let lastThreadId = environment?.[2];
const { add: AtomicsAdd } = globalThis.Atomics;
const { SharedArrayBuffer: SharedMemory } = globalThis;

export interface WorkerOptions {
  argv?: unknown[];
  env?: Record<string, string | undefined> | symbol;
  eval?: boolean;
  execArgv?: string[];
  stdin?: boolean;
  stdout?: boolean;
  stderr?: boolean;
  workerData?: unknown;
  trackUnmanagedFds?: boolean;
  transferList?: unknown[];
  resourceLimits?: Record<string, number>;
  name?: string;
}

/** Node pipes what is not asked for with `stdout` or `stderr` into the parent's own. */
function forward(source: ReadableStream, dest: { write(chunk: Buffer): boolean }): void {
  source.on('data', (chunk: Buffer) => dest.write(chunk));
}

/** Says that a worker is Vela's own. */
const kIsInternal = Symbol('kIsInternal');
let received: (worker: Worker) => { message: unknown } | undefined;
let isGone: (worker: Worker) => boolean;

const workerThreadsChannel = dc.channel('worker_threads');

export class Worker extends EventEmitter {
  threadId: number;
  stdin: Writable | Socket | null = null;
  stdout: ReadableStream;
  stderr: ReadableStream;
  resourceLimits: Record<string, number> = {};
  #child: ChildProcess | null = null;
  #name: string;
  // What the parent's messages go through.
  #channel: number | null = null;
  #links = new PortLinks(1, () => {}, () => this.#drain());
  #frames: FrameSplitter | undefined;  // The file the worker shares its event loop's times through, until it has opened it,
  // and the number they are read by.
  #loopFile: string | null = null;
  #loop = 0;
  #online = false;
  performance: {
    eventLoopUtilization(util1?: EventLoopUtilization, util2?: EventLoopUtilization): EventLoopUtilization;
  };
  #exited = false;
  // What `hasRef` of Node's handle says, which async_hooks see.
  #refed: boolean | undefined = true;
  #resource: NativeResource | undefined;
  #exitResolvers: Array<(code: number) => void> = [];
  /** Node's `kPublicPort`, of a web worker only: the others' messages do not go through one. */
  readonly publicPort: MessagePort | undefined;
  /** Those that wait for a `FRAME_ANSWER`, with the bit they asked with. */
  #asking: Array<{ bit: number; resolve: (text: Buffer) => void }> = [];
  /** The messages of an internal worker, which are taken and not listened for. */
  #received: unknown[] | undefined;

  static {
    received = (worker) => {
      const messages = worker.#received ?? [];
      if (messages.length === 0) worker.#drain();
      return messages.length === 0 ? undefined : { message: ArrayPrototypeShift(messages) };
    };
    isGone = (worker) => {
      const fd = worker.#descriptor();
      return fd === undefined || isClosed(fd);
    };
  }

  /** `null` once the worker has exited. */
  get threadName(): string | null {
    return this.#exited ? null : this.#name;
  }

  constructor(filename: string | URL, options: WorkerOptions = {}, internal?: typeof kIsInternal | WebWorkerData) {
    super();
    const web = typeof internal === 'object' ? internal : undefined;
    if (internal === kIsInternal) this.#received = [];
    if (options !== undefined && options !== null) {
      validateObject(options, 'options');
    }
    const opts = options ?? {};
    if (opts.execArgv !== undefined) {
      validateStringArray(opts.execArgv, 'options.execArgv');
    }
    let argv: string[] | undefined;
    if (opts.argv) {
      validateArray(opts.argv, 'options.argv');
      argv = ArrayPrototypeMap(opts.argv, String);
    }

    // What the worker runs: a file, or code.
    let targetPath = '';
    let source: string | undefined;
    if (web !== undefined) {
      source = '';
    } else if (opts.eval) {
      if (typeof filename !== 'string') {
        throw new ERR_INVALID_ARG_VALUE('options.eval', opts.eval, 'must be false when \'filename\' is not a string');
      }
      source = filename;
    } else if (isURL(filename) && filename.protocol === 'data:') {
      // Node imports the URL; the module that does is one.
      source = `import ${JSONStringify(`${filename}`)};\n`;
    } else if (isURL(filename)) {
      targetPath = fileURLToPath(filename);
    } else if (typeof filename !== 'string') {
      throw new ERR_INVALID_ARG_TYPE('filename', ['string', 'URL'], filename);
    } else if (pathModule.isAbsolute(filename) || RegExpPrototypeExec(/^\.\.?[\\/]/, filename) !== null) {
      targetPath = pathModule.resolve(filename);
    } else {
      throw new ERR_WORKER_PATH(filename);
    }

    let childEnv: Record<string, string | undefined>;
    if (typeof opts.env === 'object' && opts.env !== null) {
      childEnv = {};
      const entries = ObjectEntries(opts.env);
      for (let i = 0; i < entries.length; i++) childEnv[entries[i][0]] = `${entries[i][1]}`;
    } else if (opts.env == null || opts.env === SHARE_ENV) {
      // Vela: a worker is a process, so `SHARE_ENV` is a copy.
      childEnv = ObjectAssign({}, process.env);
    } else {
      throw new ERR_INVALID_ARG_TYPE('options.env', ['object', 'undefined', 'null', 'worker_threads.SHARE_ENV'], opts.env);
    }

    let name = 'WorkerThread';
    if (opts.name) {
      validateString(opts.name, 'options.name');
      name = StringPrototypeTrim(opts.name);
    }
    // Where Node makes the worker's handle.
    checkWorker();
    this.#name = name;
    this.#resource = newNativeResource({ hasRef: () => this.#refed }, 'WORKER');
    let data: Buffer | undefined;
    if (opts.workerData !== undefined) {
      const { value, moved } = detach(opts.workerData, opts.transferList);
      data = serializeMessage(value, noHead, moved, this.#links);
    }
    lastThreadId ??= new Int32Array(new SharedMemory(8));
    this.threadId = AtomicsAdd(lastThreadId, 0, 1) + 1;

    childEnv.__VELA_CHANNEL_FD = '3';
    // As Node: a worker given an environment or options reads its own `NODE_OPTIONS`.
    if (opts.execArgv === undefined && (opts.env === null || typeof opts.env !== 'object')) {
      childEnv.__VELA_NODE_OPTIONS = startupNodeOptions();
    }
    // Under the permission model a worker of `-e` may read no more than its flags say, as its options
    // are this program's (env.cc).
    if (opts.execArgv === undefined && (process._eval !== undefined || told.__VELA_EVALUATES !== undefined)) {
      childEnv.__VELA_EVALUATES = '1';
    }
    // V8's flags are the process's, whatever options the worker is given.
    if (allowNativesSyntax()) childEnv.__VELA_NATIVES_SYNTAX = '1';
    if (this.#received !== undefined) childEnv.__VELA_HOOKS_WORKER = '1';
    if (web !== undefined) childEnv.__VELA_WEB_WORKER = JSONStringify(web);
    childEnv.__VELA_WORKER_THREAD_ID = String(this.threadId);
    childEnv.__VELA_WORKER_PARENT = String(pid());
    childEnv.__VELA_PID = told.__VELA_PID ?? String(pid());
    childEnv.__VELA_PPID = told.__VELA_PPID ?? String(ppid());
    childEnv.__VELA_WORKER_NAME = name;
    childEnv.__VELA_SHARED = directory();
    childEnv.__VELA_TIME_ORIGIN = String(performance.timeOrigin);
    const entries: Array<[unknown, unknown]> = [];
    environmentData.forEach((value, key) => entries.push([key, value]));
    // Its port to the main thread, for `postMessageToThread` and `BroadcastChannel`. The worker
    // of the module hooks has none: it is not the program's.
    const mainThreadPort = this.#received === undefined ?
      (require('node:internal/worker/messaging') as typeof import('node:internal/worker/messaging')).createMainThreadPort(this.threadId, lastThreadId) :
      undefined;
    const givenEnvironment = serializeMessage(
      [entries, mainThreadPort, lastThreadId], noHead, mainThreadPort === undefined ? undefined : [mainThreadPort], this.#links);

    const loopFile = pathModule.join(tmpdir(), `vela-worker-loop-${pid()}-${this.threadId}-${DateNow()}`);
    this.#loop = watchLoop(loopFile);
    if (this.#loop !== 0) {
      this.#loopFile = loopFile;
      childEnv.__VELA_WORKER_LOOP = loopFile;
    }
    this.performance = {
      eventLoopUtilization: (util1, util2) => {
        const { 0: elapsed, 1: idle } = this.#online ? watchedLoop(this.#loop) : [-1, 0];
        return internalEventLoopUtilization(elapsed, idle, util1, util2);
      },
    };

    const args: string[] = [...childExecArgv(opts.execArgv)];
    if (source === undefined) args.push(targetPath);
    else if (argv !== undefined) args.push('--');
    if (argv !== undefined) {
      for (let i = 0; i < argv.length; i++) args.push(argv[i]);
    }

    const outStream = new Readable({ read() {} });
    const errStream = new Readable({ read() {} });
    if (!opts.stdout) forward(outStream, process.stdout);
    if (!opts.stderr) forward(errStream, process.stderr);
    this.stdout = outStream;
    this.stderr = errStream;

    // Other processes can read what a process starts with: that is only the channel, over which the
    // rest comes, and what the system reads to load the program (macOS looks the text encoding up
    // when it is not told, which takes a millisecond). Those are as this process got them.
    const systemEnv: Record<string, string> = { __VELA_CHANNEL_FD: '3' };
    const variables: string[] = [];
    const names = ObjectKeys(childEnv);
    for (let i = 0; i < names.length; i++) {
      const value = childEnv[names[i]];
      if (value === undefined) continue;
      ArrayPrototypePush(variables, names[i], `${value}`);
    }
    for (let i = 0; i < ownEnvironment.length; i += 2) {
      if (RegExpPrototypeExec(/^(?:(?:DYLD|LD)_|__CF_USER_TEXT_ENCODING$)/, ownEnvironment[i]) !== null) {
        systemEnv[ownEnvironment[i]] = ownEnvironment[i + 1];
      }
    }
    const child = spawn(process.execPath, [], {
      [kWorker]: true,
      env: systemEnv,
      // What its `process.stdout` writes comes over the channel: descriptor 1 is the program's, as
      // it is in Node's threads.
      stdio: [opts.stdin ? 'pipe' : 'ignore', 'inherit', this.#received === undefined ? 'pipe' : 'inherit', 'pipe'],
    });
    this.#child = child;
    if (child.stdio === undefined) {
      // Out of descriptors: the child has only an 'error' to tell.
      child.on('error', (error: Error & { code?: string }) => {
        this.emit('error', new ERR_WORKER_INIT_FAILED(error.code ?? ''));
        this.#ended(1);
      });
      return;
    }
    const channel = child.stdio[3] as Socket;
    const descriptor = (channel as Socket & { _handle: { fd: number } })._handle.fd;
    let writer: number;
    try {
      writer = openChannel(descriptor);
    } catch {
      child.kill('SIGKILL');
      process.nextTick(() => {
        this.emit('error', new ERR_WORKER_INIT_FAILED('EMFILE'));
        this.#ended(1);
      });
      return;
    }
    this.#channel = writer;
    const pipes: number[] = [];
    this.#eachStream((stream) => ArrayPrototypePush(pipes, (stream as Socket & { _handle: { fd: number } })._handle.fd));
    isWorker(child.pid ?? 0, this.threadId, name, this.#loop, writer, pipes);
    give(descriptor, variables, args, source, web === undefined && !opts.eval, data, givenEnvironment);
    this.#links.open((frame) => post(writer, this.#loop, frame));
    if (opts.stdin && child.stdin) {
      this.stdin = child.stdin;
    }

    const port = web === undefined ? undefined : createPort({
      send: (value, moved) => {
        if (this.#channel !== null) this.#links.post(FRAME_MESSAGE, frameHead, value, moved);
      },
      receive() {},
      drain: () => this.#drain(),
      close() {},
    });
    const sink = port === undefined ? undefined : messagePortSink(port);
    this.publicPort = port;

    const frames = new FrameSplitter((kind, body) => {
      if (kind === FRAME_OUTPUT) {
        outStream.push(body);
      } else if (kind === FRAME_ONLINE) {
        this.#online = true;
        this.#removeLoopFile();
        this.emit('online');
      } else if (kind === FRAME_CLOSE) {
        // Its other ports still read what comes.
        if (this.#links.size === 0) endChannel(writer);
        else this.#links.onEmpty = () => endChannel(writer);
      } else if (this.#links.frame(kind, body)) {
        return;
      } else if (kind === FRAME_MESSAGE) {
        const { value, ports } = deserializeMessage(body, this.#links);
        if (sink !== undefined) sink.message(value, ports);
        else if (this.#received !== undefined) ArrayPrototypePush(this.#received, value);
        else this.emit('message', value);
      } else if (kind === FRAME_ANSWER) {
        const asking = this.#asking;
        this.#asking = [];
        for (let i = 0; i < asking.length; i++) {
          if (asking[i].bit === body[0]) asking[i].resolve(body.subarray(1));
          else ArrayPrototypePush(this.#asking, asking[i]);
        }
      } else if (kind === FRAME_ERROR) {
        this.emit('error', deserializeError(body));
      } else if (kind === FRAME_UNCOMPILED) {
        // Node's worker is there before it looks at its program.
        this.#online = true;
        this.emit('online');
        this.emit('error', uncompiledError(body));
      }
    });
    this.#frames = frames;
    channel.on('data', (chunk: Buffer) => frames.push(chunk));

    // A message for a worker that has gone is dropped, as a port drops it.
    channel.on('error', () => {});

    let errText = '';
    child.stderr?.on('data', (chunk: Buffer) => {
      errText += chunk.toString('utf8');
      errStream.push(chunk);
    });

    // Not 'exit': the worker's last output and messages may still be in the pipe.
    child.on('close', (code: number | null) => {
      sink?.closed();
      this.#ended(code ?? 1, errText);
    });

    child.on('error', (err: Error) => {
      this.emit('error', err);
    });

    process.nextTick(() => process.emit('worker', this));
    if (workerThreadsChannel.hasSubscribers) {
      workerThreadsChannel.publish({ worker: this });
    }
  }

  /** The parent's end of the channel, while it is open. */
  #descriptor(): number | undefined {
    const channel = this.#child?.stdio?.[3] as (Socket & { _handle: { fd: number } | null }) | null | undefined;
    return channel?._handle?.fd;
  }

  /** Takes what the worker has sent, without waiting. */
  #drain(): void {
    const fd = this.#descriptor();
    if (fd !== undefined && this.#frames !== undefined) drainFrames(fd, this.#loop, this.#frames);
  }

  /** The worker's process is gone, or never came to be. */
  #ended(code: number, errText = ''): void {
    // One that never came online and did not say why: only its report tells.
    const compiled = this.#online;
    if (this.#received === undefined) {
      (require('node:internal/worker/messaging') as typeof import('node:internal/worker/messaging')).destroyMainThreadPort(this.threadId);
    }
    this.#exited = true;
    this.#online = false;
    this.threadId = -1;
    this.#removeLoopFile();
    unwatchLoop(this.#loop);
    this.#links.end();
    if (this.#channel !== null) closeChannel(this.#channel);
    this.#channel = null;
    this.stdout.push(null);
    this.stderr.push(null);
    this.removeAllListeners('message');
    this.removeAllListeners('messageerror');
    if (!compiled && code !== 0 && errText.length > 0 && this.listenerCount('error') > 0) {
      this.emit('error', new Error(StringPrototypeTrim(errText)));
    }
    this.emit('exit', code);
    this.removeAllListeners();
    // Node's handle goes once the loop has closed it.
    setImmediate(() => {
      this.#refed = undefined;
      if (this.#resource !== undefined) destroyNativeResource(this.#resource);
    });
    for (let i = 0; i < this.#exitResolvers.length; i++) {
      this.#exitResolvers[i](code);
    }
    this.#exitResolvers = [];
  }

  #removeLoopFile(): void {
    if (this.#loopFile === null) return;
    removeLoopFile(this.#loopFile);
    this.#loopFile = null;
  }

  /** What the worker answers when asked with `bit`. As in Node nothing settles it when it ends first. */
  #ask(bit: number): Promise<Buffer> {
    const child = this.#exited ? undefined : this.#child?.pid;
    if (child === undefined || !ask(child, this.#loop, bit)) return PromiseReject(new ERR_WORKER_NOT_RUNNING());
    return new Promise<Buffer>((resolve) => ArrayPrototypePush(this.#asking, { bit, resolve }));
  }

  getHeapSnapshot(options?: HeapSnapshotOptions): Promise<ReadableStream> {
    const {
      HeapSnapshotStream,
      getHeapSnapshotOptions,
    } = require('node:internal/heap_utils') as typeof import('node:internal/heap_utils');
    const { 1: numbers } = getHeapSnapshotOptions(options);
    return PromisePrototypeThen(this.#ask(ASK_SNAPSHOT << numbers), (text) => new HeapSnapshotStream(text));
  }

  getHeapStatistics(): Promise<Record<string, number>> {
    return PromisePrototypeThen(this.#ask(ASK_STATISTICS), (text) => JSONParse(text.toString()) as Record<string, number>);
  }

  cpuUsage(prev?: { user: number; system: number }): Promise<{ user: number; system: number }> {
    if (prev) {
      validateObject(prev, 'prev');
      validateNumber(prev.user, 'prev.user', 0, NumberMAX_SAFE_INTEGER);
      validateNumber(prev.system, 'prev.system', 0, NumberMAX_SAFE_INTEGER);
    }
    // Vela: a worker is a process, so its thread's time is the process's.
    const child = this.#exited ? undefined : this.#child?.pid;
    const current = child === undefined ? undefined : processCpuUsage(child);
    if (current === undefined) return PromiseReject(new ERR_WORKER_NOT_RUNNING());
    const { 0: user, 1: system } = current;
    return PromiseResolve(prev ? { user: user - prev.user, system: system - prev.system } : { user, system });
  }

  postMessage(value: unknown, transfer?: unknown): void {
    if (this.#exited || this.#channel === null) return;
    const { value: sent, moved } = detach(value, transfer);
    this.#links.post(FRAME_MESSAGE, frameHead, sent, moved);
  }

  terminate(): Promise<number | undefined> {
    if (this.#exited) return PromiseResolve(undefined);
    return new Promise<number>((resolve) => {
      this.#exitResolvers.push(resolve);
      this.ref();
      this.#child?.kill('SIGTERM');
    });
  }

  ref(): void {
    if (this.#exited) return;
    this.#refed = true;
    this.#child?.ref();
    this.publicPort?.ref();
    this.#eachStream((stream) => stream.ref());
  }

  unref(): void {
    if (this.#exited) return;
    this.#refed = false;
    this.#child?.unref();
    this.publicPort?.unref();
    this.#eachStream((stream) => stream.unref());
  }

  #eachStream(visit: (stream: Socket) => void): void {
    const streams = this.#child?.stdio ?? [];
    for (let i = 0; i < streams.length; i++) {
      if (streams[i]) visit(streams[i] as Socket);
    }
  }
}

/** The thread of a web worker (`internal/webworker`). */
export class WebWorkerThread extends Worker {
  constructor(filename: string | URL, options: WorkerOptions, web: WebWorkerData) {
    super(filename, options, web);
  }
}

/** The worker for the hooks of `module.register` (`internal/modules/esm/worker`). */
export class InternalWorker extends Worker {
  constructor(options: WorkerOptions) {
    super('', { ...options, eval: true }, kIsInternal);
  }

  /** The next message, without waiting. */
  receiveMessageSync(): { message: unknown } | undefined {
    return received(this);
  }

  /** Whether its process has ended, though its messages may not be read yet. */
  isGone(): boolean {
    return isGone(this);
  }
}
