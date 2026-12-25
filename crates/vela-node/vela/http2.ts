// Ported from Node.js v26.12.1, src/node_http2.cc (MIT: see crates/vela-node/LICENSE).
// `internalBinding('http2')`. What nghttp2 does is in src/http2.rs, which stops wherever Node's C++ is
// called back; the callbacks are made here. A read or a write crosses to the host once, and once more
// for each callback in it.

import {
  destroyNativeResource,
  enterNativeScope,
  leaveNativeScope,
  newNativeResource,
  symbols,
  type NativeResource,
} from 'node:internal/async_hooks';
import { FastBuffer } from 'node:internal/buffer';
import { emitPerf, hasObserver } from 'node:internal/perf/observe';
import { now } from 'node:internal/perf/utils';
import { UV_ECANCELED, UV_EOF, UV_EPIPE } from 'node:internal/uv';
import { addHostClass } from 'node:internal/uncloneable';
import { constants, nameForErrorCode, nghttp2ErrorString } from 'vela:node/http2_constants';
import { JSStream } from 'vela:node/js_stream';
import * as host from 'vela:node/nghttp2';
import { StreamBase, WriteWrap, type ShutdownWrap, type StreamHandle } from 'vela:node/stream_wrap';

const {
  ArrayPrototypePush,
  ArrayPrototypeShift,
  ArrayPrototypeSlice,
  ArrayPrototypeSplice,
  Float64Array,
  ReflectApply,
  RegExpPrototypeExec,
  SafeMap,
  Uint32Array,
  Uint8Array,
} = primordials;

const { owner_symbol } = symbols;
const { runJobs, setNativeImmediate } = internalBinding('vela_loop');
const { triggerUncaughtException } = internalBinding('errors');

const {
  NGHTTP2_CANCEL,
  NGHTTP2_REFUSED_STREAM,
  NGHTTP2_SESSION_SERVER,
  STREAM_OPTION_EMPTY_PAYLOAD,
  STREAM_OPTION_GET_TRAILERS,
} = constants;
const NGHTTP2_ERR_PROTO = -505;

// Where the session's `fields` have what (`SessionJSFields`).
const kBitfield = 0;
const kSessionPriorityListenerCount = 1;
const kSessionFrameErrorListenerCount = 2;
const kSessionMaxInvalidFrames = 4;
const kSessionMaxRejectedStreams = 8;
const kSessionUint8FieldCount = 12;

// The bits of `kBitfield`.
const kSessionHasRemoteSettingsListeners = 0;
const kSessionRemoteSettingsIsUpToDate = 1;
const kSessionHasPingListeners = 2;
const kSessionHasAltsvcListeners = 3;

const IDX_SETTINGS_COUNT = 7;
const IDX_OPTIONS_MAX_OUTSTANDING_PINGS = 6;
const IDX_OPTIONS_MAX_OUTSTANDING_SETTINGS = 7;
const IDX_OPTIONS_FLAGS = 14;
/** The settings in the order they are sent: where `settingsBuffer` has each, and its number. */
const kSettings = [[0, 1], [1, 2], [4, 3], [2, 4], [3, 5], [5, 6], [6, 8]];
const kDefaultSettings = [4096, 1, 65535, 16384, 4294967295, 65535, 0];
const kMaxAdditionalSettings = 10;

const sessionState = new Float64Array(9);
const streamState = new Float64Array(6);
const streamStats = new Float64Array(6);
const sessionStats = new Float64Array(9);
const settingsBuffer = new Uint32Array(IDX_SETTINGS_COUNT + 2 + 2 * kMaxAdditionalSettings);
const optionsBuffer = new Uint32Array(IDX_OPTIONS_FLAGS + 1);

// The host's events (`EVENT_…` of src/http2.rs), and where `info` has what about one.
const kEventDone = 0;
const kEventFailed = 1;
const kEventHeaders = 2;
const kEventData = 3;
const kEventEnd = 4;
const kEventClosed = 5;
const kEventSettings = 6;
const kEventSettingsAck = 7;
const kEventPing = 8;
const kEventGoaway = 9;
const kEventAltSvc = 10;
const kEventOrigin = 11;
const kEventError = 12;
const kEventNotSent = 13;
const kEventTrailers = 14;
const kEventFlush = 15;
const kAt = 0;
const kEvent = 1;
const kFirst = 2;
const kSecond = 3;
const kThird = 4;
const kHeaderCount = 5;
const kWants = 6;
const kWantsRead = 1;
const kWantsWrite = 2;
const kSentGoaway = 4;
const kFinishedWrites = 8;

const info = new Uint32Array(8);
/** What `host.streamStats` fills. */
const stats = new Float64Array(4);
const kReceivedBytes = 0;
const kSentBytes = 1;
const kFirstByteSent = 2;
const kAvailable = 3;

/** A function of core.js; a method, for its parameters may be narrower than what is known here. */
type Callback = { callback(this: object, ...args: unknown[]): unknown }['callback'];

/** Headers for the host: `name\0value\0flags` for each, and how many. */
type HeaderList = readonly [headers: string, count: number];

/** What core.js is called back with, as `setCallbackFunctions` takes it. */
const callbacks: { [name in 'error' | 'priority' | 'settings' | 'ping' | 'headers' | 'frameError' | 'goawayData' |
  'altsvc' | 'origin' | 'streamTrailers' | 'streamClose']?: Callback } = { __proto__: null } as object;

function setCallbackFunctions(
  error: Callback,
  priority: Callback,
  settings: Callback,
  ping: Callback,
  headers: Callback,
  frameError: Callback,
  goawayData: Callback,
  altsvc: Callback,
  origin: Callback,
  streamTrailers: Callback,
  streamClose: Callback,
): void {
  callbacks.error = error;
  callbacks.priority = priority;
  callbacks.settings = settings;
  callbacks.ping = ping;
  callbacks.headers = headers;
  callbacks.frameError = frameError;
  callbacks.goawayData = goawayData;
  callbacks.altsvc = altsvc;
  callbacks.origin = origin;
  callbacks.streamTrailers = streamTrailers;
  callbacks.streamClose = streamClose;
}

/** `NODE_DEBUG_NATIVE=http2`: what Node's C++ prints, except for what is said about each frame. */
const isDebug = RegExpPrototypeExec(/(?:^|,)\s*http2\s*(?:,|$)/i, process.env.NODE_DEBUG_NATIVE ?? '') !== null;

function debug(about: Connection | StreamRecord, message: string): void {
  process._rawDebug(`${about.debugName} ${message}`);
}

// Who called: JavaScript, which gets what a callback throws once the call is over; the event loop, after
// whose callbacks the jobs run; or an immediate, which has them run at its end.
const kFromScript = 0;
const kFromLoop = 1;
const kFromImmediate = 2;
let from = kFromScript;

/** What a callback threw while JavaScript waits below. */
let thrown: { error: unknown } | undefined;

function failed(error: unknown): void {
  if (from === kFromScript) thrown ??= { error };
  else triggerUncaughtException(error, false);
}

/** Gives JavaScript what a callback of this call threw. */
function rethrow(): void {
  if (from !== kFromScript || thrown === undefined) return;
  const { error } = thrown;
  thrown = undefined;
  throw error;
}

/** Runs `run` as called from the event loop or from an immediate. */
function enterFrom(caller: number, run: () => void): void {
  const before = from;
  from = caller;
  try {
    run();
  } finally {
    from = before;
  }
}

/** Node's `MakeCallback`: `undefined` when it threw. */
function call(made: NativeResource, receiver: object, callback: Callback | undefined, args: unknown[]): unknown {
  if (callback === undefined) return undefined;
  const caller = from;
  from = kFromScript;
  enterNativeScope(made, receiver);
  let result: unknown;
  let error: { error: unknown } | undefined;
  try {
    result = ReflectApply(callback, receiver, args);
  } catch (caught) {
    error = { error: caught };
  }
  leaveNativeScope(error !== undefined);
  from = caller;
  if (error !== undefined) failed(error.error);
  if (caller === kFromLoop) drain();
  return result;
}

/** Runs the jobs, whose errors are uncaught: what the host is in the middle of goes on. */
function drain(): void {
  for (;;) {
    try {
      runJobs();
      return;
    } catch (error) {
      triggerUncaughtException(error, false);
    }
  }
}

/** Ends a write; its `oncomplete` is JavaScript. */
function finishWrite(req: WriteWrap, status: number): void {
  const caller = from;
  from = kFromScript;
  let error: { error: unknown } | undefined;
  try {
    req.finish(status);
  } catch (caught) {
    error = { error: caught };
  }
  from = caller;
  if (error !== undefined) failed(error.error);
  if (caller === kFromLoop) drain();
}

/** What waits for the peer's answer: Node's `Http2Ping` and `Http2Settings`. */
class Outstanding {
  #made: NativeResource;
  #callback: Callback;
  #start: number;

  constructor(type: 'HTTP2PING' | 'HTTP2SETTINGS', callback: Callback) {
    this.#made = newNativeResource(this, type);
    this.#callback = callback;
    this.#start = now();
  }

  /** How long it took. */
  done(ack: boolean, payload?: Uint8Array): number {
    const duration = now() - this.#start;
    call(this.#made, this, this.#callback, [ack, duration, payload]);
    destroyNativeResource(this.#made);
    return duration;
  }
}

/** The settings `settingsBuffer` says are given: the number and the value of each. */
function givenSettings(): Uint32Array {
  const flags = settingsBuffer[IDX_SETTINGS_COUNT];
  const pairs: number[] = [];
  for (let i = 0; i < kSettings.length; i++) {
    const { 0: at, 1: id } = kSettings[i];
    if (flags & (1 << at)) ArrayPrototypePush(pairs, id, settingsBuffer[at]);
  }
  const more = settingsBuffer[IDX_SETTINGS_COUNT + 1];
  for (let i = 0; i < more; i++) {
    const at = IDX_SETTINGS_COUNT + 2 + i * 2;
    ArrayPrototypePush(pairs, settingsBuffer[at], settingsBuffer[at + 1]);
  }
  return new Uint32Array(pairs);
}

function refreshDefaultSettings(): void {
  let flags = 0;
  for (let i = 0; i < kDefaultSettings.length; i++) {
    settingsBuffer[i] = kDefaultSettings[i];
    flags |= 1 << i;
  }
  settingsBuffer[IDX_SETTINGS_COUNT] = flags;
  settingsBuffer[IDX_SETTINGS_COUNT + 1] = 0;
}

function packSettings(): Uint8Array | undefined {
  const packed = host.packSettings(givenSettings());
  return packed === undefined ? undefined : new FastBuffer(packed);
}

function bytesOf(view: ArrayBufferView): Uint8Array {
  return new Uint8Array(view.buffer, view.byteOffset, view.byteLength);
}

/** One stream's side of a [Connection]. */
class StreamRecord {
  readonly id: number;
  readonly session: Connection;
  readonly made: NativeResource;
  readonly handle: Http2Stream;
  readonly start = now();
  /** The writes that did not go out. */
  readonly writes: WriteWrap[] = [];
  destroyed = false;
  writable: boolean;
  code = 0;
  firstHeader = 0;
  firstByte = 0;

  constructor(id: number, handle: Http2Stream, writable: boolean, session: Connection) {
    this.id = id;
    this.session = session;
    this.handle = handle;
    this.writable = writable;
    this.made = newNativeResource(handle, 'HTTP2STREAM');
  }

  get debugName(): string {
    return `HttpStream ${this.id} (${this.made.asyncId}) [${this.session.debugName}]`;
  }
}

/** Node's C++ `Http2Session`, with `nghttp2_session` behind `#id`. */
class Connection {
  readonly handle: Http2Session;
  readonly made: NativeResource;
  readonly fields = new Uint8Array(kSessionUint8FieldCount);
  readonly #limits: Uint32Array;
  readonly #isServer: boolean;
  #id: number;
  #stream: StreamHandle | undefined;
  readonly #streams: Map<number, StreamRecord> = new SafeMap();

  // Node's `SessionBitfieldFlags`.
  #inScope = false;
  #writeScheduled = false;
  #sending = false;
  #writing = false;
  #receiving = false;
  #closing = false;
  #destroyed = false;
  #readingStopped = false;
  #pendingClose: { code: number | undefined; socketClosed: boolean } | undefined;
  #graceful = false;
  #goawayInitiated = false;
  #internalGoaway = false;

  readonly #pings: Outstanding[] = [];
  readonly #settings: Outstanding[] = [];
  readonly #maxPings: number;
  readonly #maxSettings: number;
  /** The writes whose bytes are in what the socket writes now. */
  #outgoing: WriteWrap[] = [];
  /** The streams to be reset once what is there went out. */
  #pendingResets: number[] = [];
  chunksSent = 0;

  readonly #start = now();
  #dataSent = 0;
  #dataReceived = 0;
  #streamCount = 0;
  #maxStreams = 0;
  #averageDuration = 0;
  #pingRtt = 0;
  /** `host.frames`, once the host has forgotten the connection. */
  #frames: number[] = [];

  constructor(handle: Http2Session, type: number) {
    this.handle = handle;
    this.made = newNativeResource(handle, 'HTTP2SESSION');
    this.#isServer = type === NGHTTP2_SESSION_SERVER;
    this.#limits = new Uint32Array(this.fields.buffer, kSessionMaxInvalidFrames, 2);
    this.#limits[0] = 1000;
    this.#limits[1] = 100;
    const flags = optionsBuffer[IDX_OPTIONS_FLAGS];
    const outstanding = (at: number): number => (flags & (1 << at) ? optionsBuffer[at] : 10);
    this.#maxPings = outstanding(IDX_OPTIONS_MAX_OUTSTANDING_PINGS);
    this.#maxSettings = outstanding(IDX_OPTIONS_MAX_OUTSTANDING_SETTINGS);
    // Which settings of the peer JavaScript asks for: only their numbers are there.
    const custom = new Uint32Array(settingsBuffer[IDX_SETTINGS_COUNT + 1]);
    for (let i = 0; i < custom.length; i++) custom[i] = settingsBuffer[IDX_SETTINGS_COUNT + 2 + i * 2];
    this.#id = host.create(this.#isServer, optionsBuffer, custom);
    if (isDebug) debug(this, 'session created');
  }

  get debugName(): string {
    return `Http2Session ${this.#isServer ? 'server' : 'client'} (${this.made.asyncId})`;
  }

  get id(): number {
    return this.#id;
  }

  // ---- Scopes: what is submitted in one is written at once, after it ----

  enter(): boolean {
    if (this.#inScope || this.#writeScheduled) return false;
    this.#inScope = true;
    return true;
  }

  leave(entered: boolean): void {
    if (!entered) return;
    this.#inScope = false;
    if (!this.#writeScheduled) this.#maybeScheduleWrite();
  }

  #maybeScheduleWrite(): void {
    if (!(host.wants(this.#id) & kWantsWrite)) return;
    this.#writeScheduled = true;
    if (isDebug) debug(this, 'scheduling write');
    setNativeImmediate(() => {
      // It may have been written in the meantime.
      if (!this.#writeScheduled) return;
      enterFrom(kFromImmediate, () => {
        enterNativeScope(this.made, this.handle);
        this.sendPending();
        leaveNativeScope(false);
      });
    });
  }

  // ---- The socket ----

  consume(stream: StreamHandle): void {
    this.#stream = stream;
    if (isDebug) debug(this, 'i/o stream consumed');
    if (stream instanceof JSStream) host.cutPieces(this.#id);
    stream.consume?.((bytes) => {
      // A JSStream's bytes come from JavaScript.
      enterFrom(stream instanceof JSStream ? kFromScript : kFromLoop, () => this.read(bytes));
      rethrow();
    });
  }

  read(bytes: Uint8Array | undefined): void {
    const scope = this.enter();
    this.#receive(bytes);
    this.#maybeStopReading();
    this.leave(scope);
  }

  #receive(bytes: Uint8Array | undefined): void {
    const id = this.#id;
    const { handle, made } = this;
    let at = 0;
    let error = 0;
    let customError: string | null = null;
    this.#receiving = true;
    for (;;) {
      info[kAt] = at;
      info[kFirst] = this.#limits[0];
      info[kSecond] = this.#limits[1];
      const found = bytes === undefined ? host.receiveRead(id, info) : host.receive(id, info, bytes);
      at = info[kAt];
      const event = info[kEvent];
      const first = info[kFirst];
      const second = info[kSecond];
      const third = info[kThird];
      if (event === kEventDone) break;
      switch (event) {
        case kEventFailed:
          error = first | 0;
          if (second !== 0) customError = 'ERR_HTTP2_TOO_MANY_INVALID_FRAMES';
          break;
        case kEventHeaders:
          this.#headers(first, second, third, info[kHeaderCount], found as string[]);
          break;
        case kEventData: {
          const record = this.#streams.get(first);
          if (record === undefined || record.destroyed) break;
          if (record.firstByte === 0) record.firstByte = now() - record.start;
          const data = new Uint8Array(found as ArrayBuffer);
          call(record.made, record.handle, record.handle.emitRead, [data]);
          break;
        }
        case kEventEnd: {
          const record = this.#streams.get(first);
          if (isDebug) debug(this, `handling data frame for stream ${first}`);
          if (record !== undefined && !record.destroyed) {
            call(record.made, record.handle, record.handle.emitEnd, [UV_EOF]);
          }
          break;
        }
        case kEventClosed:
          this.#streamClosed(first, second, third !== 0);
          break;
        case kEventSettings:
          if (isDebug) debug(this, 'handling settings frame');
          this.fields[kBitfield] &= ~(1 << kSessionRemoteSettingsIsUpToDate);
          if (this.#has(kSessionHasRemoteSettingsListeners)) call(made, handle, callbacks.settings, []);
          break;
        case kEventSettingsAck: {
          const settings = ArrayPrototypeShift(this.#settings);
          if (settings !== undefined) settings.done(true);
          else call(made, handle, callbacks.error, [NGHTTP2_ERR_PROTO]);
          break;
        }
        case kEventPing: {
          const payload = new FastBuffer(found as ArrayBuffer);
          if (first === 0) {
            if (this.#has(kSessionHasPingListeners)) call(made, handle, callbacks.ping, [payload]);
            break;
          }
          const ping = ArrayPrototypeShift(this.#pings);
          if (ping !== undefined) this.#pingRtt = ping.done(true, payload);
          else call(made, handle, callbacks.error, [NGHTTP2_ERR_PROTO]);
          break;
        }
        case kEventGoaway: {
          if (isDebug) debug(this, 'handling goaway frame');
          const data = found === undefined ? undefined : new FastBuffer(found as ArrayBuffer);
          call(made, handle, callbacks.goawayData, [first, second, data]);
          break;
        }
        case kEventAltSvc: {
          if (!this.#has(kSessionHasAltsvcListeners)) break;
          const { 0: origin, 1: value } = found as string[];
          call(made, handle, callbacks.altsvc, [first, origin, value]);
          break;
        }
        case kEventOrigin:
          call(made, handle, callbacks.origin, [found]);
          break;
        case kEventError:
          call(made, handle, callbacks.error, [first | 0]);
          break;
        case kEventFlush:
          this.sendPending();
          break;
      }
      if (event === kEventFailed) break;
    }
    this.#receiving = false;
    this.#dataReceived += at;
    if (isDebug) debug(this, `receiving ${at} bytes`);

    // Before what was queued goes out, for GOAWAY not to come after pending RST_STREAM frames.
    const pending = this.#pendingClose;
    if (pending !== undefined && !this.#destroyed) {
      this.#pendingClose = undefined;
      this.#finishClose(pending.code, pending.socketClosed);
    }
    if (error === 0) {
      if (!this.#destroyed) this.sendPending();
    } else {
      call(made, handle, callbacks.error, [error, customError]);
    }
  }

  #has(listeners: number): boolean {
    return (this.fields[kBitfield] & (1 << listeners)) !== 0;
  }

  #headers(id: number, category: number, flags: number, count: number, found: string[]): void {
    let record = this.#streams.get(id);
    if (record === undefined) record = this.#addStream(id, true);
    if (record.destroyed) return;
    if (isDebug) debug(this, `handle headers frame for stream ${id}`);
    if (record.firstHeader === 0) record.firstHeader = now() - record.start;
    const length = count * 2;
    const headers = found.length === length ? found : ArrayPrototypeSlice(found, 0, length);
    const sensitive = found.length === length ? [] : ArrayPrototypeSlice(found, length);
    call(this.made, this.handle, callbacks.headers, [record.handle, id, category, flags, headers, sensitive]);
  }

  #streamClosed(id: number, code: number, peerReset: boolean): void {
    const record = this.#streams.get(id);
    if (record === undefined) {
      // Its headers were wrong: JavaScript never had it.
      host.forgetStream(this.#id, id);
      return;
    }
    if (isDebug) debug(this, `stream ${id} closed with code: ${code}`);
    if (record.destroyed) return;
    record.code = code;
    if (isDebug) debug(record, `closed with code ${code}`);
    const taken = call(record.made, record.handle, callbacks.streamClose, [code, peerReset]);
    if (taken === undefined || taken === false) this.destroyStream(record);
  }

  /** Writes what is queued: 1 when that is being done already. */
  sendPending(): number {
    if (this.#destroyed) return 0;
    this.#writeScheduled = false;
    if (this.#sending) return 1;
    this.#sending = true;
    if (isDebug) debug(this, 'sending pending data');

    const id = this.#id;
    let bytes: ArrayBuffer | undefined;
    let wants = 0;
    for (;;) {
      const found = host.send(id, info);
      const event = info[kEvent];
      const first = info[kFirst];
      const second = info[kSecond];
      const third = info[kThird];
      wants = info[kWants];
      if (wants & kSentGoaway && !this.#closing && !this.#destroyed && !this.#graceful && !this.#goawayInitiated) {
        // Not JavaScript's: the peer did something wrong.
        this.#internalGoaway = true;
      }
      if (event === kEventDone) {
        bytes = found;
        break;
      }
      switch (event) {
        case kEventNotSent:
          call(this.made, this.handle, callbacks.frameError, [first, second, third]);
          break;
        case kEventTrailers: {
          const record = this.#streams.get(first);
          if (record !== undefined && !record.destroyed) call(record.made, record.handle, callbacks.streamTrailers, []);
          break;
        }
        case kEventClosed:
          this.#streamClosed(first, second, third !== 0);
          break;
      }
      if (event === kEventFailed) break;
    }
    if (wants & kFinishedWrites) {
      const finished = host.finished(id);
      for (let i = 0; i < finished.length; i++) {
        const record = this.#streams.get(finished[i]);
        const req = record === undefined ? undefined : ArrayPrototypeShift(record.writes);
        if (req !== undefined) ArrayPrototypePush(this.#outgoing, req);
      }
    }

    const stream = this.#stream;
    if (stream === undefined || bytes === undefined) {
      this.#clearOutgoing();
      return 0;
    }
    this.#dataSent += bytes.byteLength;
    this.chunksSent++;
    this.#writing = true;
    const result = stream instanceof JSStream ?
      stream.writev(null, this.#pieces(bytes), true) : stream.writeBuffer(null, new Uint8Array(bytes));
    if (typeof result === 'number' || result.writeStatus !== null) {
      this.#writing = false;
      this.#clearOutgoing();
      this.#maybeNotifyGracefulClose();
    } else {
      result.oncomplete = () => {
        enterFrom(stream instanceof JSStream ? kFromScript : kFromLoop, () => this.#afterWrite());
        rethrow();
      };
    }

    this.#maybeStopReading();
    if (this.#internalGoaway) {
      this.#internalGoaway = false;
      if (!this.#closing && !this.#destroyed) call(this.made, this.handle, callbacks.error, [NGHTTP2_ERR_PROTO]);
    }
    return 0;
  }

  /** What a stream of JavaScript's is written one by one. */
  #pieces(bytes: ArrayBuffer): Uint8Array[] {
    const ends = host.pieces(this.#id);
    const pieces: Uint8Array[] = [];
    let from = 0;
    for (let i = 0; i < ends.length; i++) {
      ArrayPrototypePush(pieces, new Uint8Array(bytes, from, ends[i] - from));
      from = ends[i];
    }
    return pieces;
  }

  #clearOutgoing(): void {
    this.#sending = false;
    const outgoing = this.#outgoing;
    if (outgoing.length > 0) {
      this.#outgoing = [];
      // An error is the socket's to tell of.
      for (let i = 0; i < outgoing.length; i++) finishWrite(outgoing[i], 0);
    }
    // RST_STREAM goes before all else that is queued, so that had to be written first.
    const resets = this.#pendingResets;
    if (resets.length > 0) {
      this.#pendingResets = [];
      this.sendPending();
      for (let i = 0; i < resets.length; i++) {
        const record = this.#streams.get(resets[i]);
        if (record !== undefined) this.#flushReset(record);
      }
    }
  }

  #afterWrite(): void {
    this.#maybeNotifyGracefulClose();
    this.#writing = false;
    this.#clearOutgoing();
    const stream = this.#stream;
    if (this.#readingStopped && !this.#writing && host.wants(this.#id) & kWantsRead) {
      this.#readingStopped = false;
      stream?.readStart();
    }
    if (this.#destroyed) {
      this.#done();
      return;
    }
    if (!this.#writeScheduled) this.#maybeScheduleWrite();
  }

  #maybeStopReading(): void {
    if (this.#readingStopped || this.#closing) return;
    if (!(host.wants(this.#id) & kWantsRead)) {
      this.#readingStopped = true;
      this.#stream?.readStop();
    }
  }

  // ---- The end ----

  close(code: number | undefined, socketClosed: boolean): void {
    if (this.#closing) return;
    this.#closing = true;
    if (isDebug) debug(this, 'closing session');
    host.setClosing(this.#id, true);
    // The host is not done with what was read.
    if (this.#receiving) this.#pendingClose = { code, socketClosed };
    else this.#finishClose(code, socketClosed);
  }

  #finishClose(code: number | undefined, socketClosed: boolean): void {
    if (this.#stream !== undefined) {
      this.#readingStopped = true;
      this.#stream.readStop();
    }
    // The peer is told, unless there is no way to.
    if (!socketClosed) {
      if (isDebug) debug(this, `terminating session with code ${code ?? 0}`);
      host.terminate(this.#id, code ?? 0);
      this.sendPending();
    } else if (this.#stream !== undefined) {
      this.#stream.consume?.(undefined);
      this.#stream = undefined;
    }
    this.#destroyed = true;
    // Else after the write.
    if (!this.#writing || this.#stream === undefined) this.#done();
    while (this.#pings.length > 0) {
      const ping = ArrayPrototypeShift(this.#pings)!;
      setNativeImmediate(() => enterFrom(kFromImmediate, () => {
        ping.done(false);
      }));
    }
    this.#emitStatistics();
  }

  #done(): void {
    if (isDebug) debug(this, 'make done session callback');
    call(this.made, this.handle, this.handle.ondone ?? undefined, []);
    if (this.#stream !== undefined) {
      this.#readingStopped = false;
      this.#stream.readStart();
    }
    this.#release();
  }

  /** The host forgets the connection once JavaScript has nothing of it. */
  #release(): void {
    if (this.#id === 0 || !this.#destroyed || this.#writing || this.#streams.size > 0) return;
    if (isDebug) debug(this, 'freeing nghttp2 session');
    // The statistics may still be asked for.
    if (hasObserver('http2')) this.#frames = host.frames(this.#id);
    host.close(this.#id);
    this.#id = 0;
    destroyNativeResource(this.made);
  }

  setGracefulClose(): void {
    this.#graceful = true;
  }

  #maybeNotifyGracefulClose(): void {
    if (!this.#graceful || this.hasPendingData()) return;
    call(this.made, this.handle, this.handle.ongracefulclosecomplete ?? undefined, []);
  }

  hasPendingData(): boolean {
    return (host.wants(this.#id) & (kWantsRead | kWantsWrite)) !== 0;
  }

  #emitStatistics(): void {
    if (!hasObserver('http2')) return;
    const { 0: framesReceived = 0, 1: framesSent = 0 } = this.#id === 0 ? this.#frames : host.frames(this.#id);
    const start = this.#start;
    const duration = now() - start;
    const detail = {
      bytesWritten: this.#dataSent,
      bytesRead: this.#dataReceived,
      framesReceived,
      framesSent,
      maxConcurrentStreams: this.#maxStreams,
      pingRTT: this.#pingRtt * 1e6,
      streamAverageDuration: this.#averageDuration,
      streamCount: this.#streamCount,
      type: this.#isServer ? 'server' : 'client',
    };
    setNativeImmediate(() => emitPerf('http2', 'Http2Session', start, duration, detail));
  }

  // ---- What JavaScript submits ----

  ping(payload: Uint8Array | undefined, callback: Callback): boolean {
    const ping = new Outstanding('HTTP2PING', callback);
    if (this.#pings.length === this.#maxPings) {
      ping.done(false);
      return false;
    }
    const scope = this.enter();
    host.ping(this.#id, payload ?? new Uint8Array(new Float64Array([now()]).buffer));
    this.leave(scope);
    ArrayPrototypePush(this.#pings, ping);
    return true;
  }

  settings(callback: Callback): boolean {
    const settings = new Outstanding('HTTP2SETTINGS', callback);
    if (this.#settings.length === this.#maxSettings) {
      settings.done(false);
      return false;
    }
    const scope = this.enter();
    host.settings(this.#id, givenSettings());
    this.leave(scope);
    ArrayPrototypePush(this.#settings, settings);
    return true;
  }

  goaway(code: number, lastStreamId: number, data: ArrayBufferView | undefined): void {
    if (this.#destroyed) return;
    if (isDebug) debug(this, 'submitting goaway');
    this.#goawayInitiated = true;
    const scope = this.enter();
    host.goaway(this.#id, code, lastStreamId, data === undefined ? undefined : bytesOf(data));
    this.leave(scope);
  }

  request(headers: HeaderList, options: number): Http2Stream | number {
    const scope = this.enter();
    const isEmpty = (options & STREAM_OPTION_EMPTY_PAYLOAD) !== 0;
    const id = host.request(this.#id, headers[0], isEmpty, (options & STREAM_OPTION_GET_TRAILERS) !== 0);
    const result = id > 0 ? this.#addStream(id, !isEmpty).handle : id;
    this.leave(scope);
    return result;
  }

  push(parent: number, headers: HeaderList, options: number): Http2Stream | number {
    const scope = this.enter();
    const isEmpty = (options & STREAM_OPTION_EMPTY_PAYLOAD) !== 0;
    const id = host.push(this.#id, parent, headers[0], isEmpty, (options & STREAM_OPTION_GET_TRAILERS) !== 0);
    const result = id > 0 ? this.#addStream(id, !isEmpty).handle : id;
    this.leave(scope);
    return result;
  }

  // ---- Streams ----

  #addStream(id: number, writable: boolean): StreamRecord {
    const handle = new Http2Stream(this, id, writable);
    const record = Http2Stream.record(handle);
    if (isDebug) debug(this, `Adding stream: ${id}`);
    this.#streams.set(id, record);
    this.#streamCount++;
    if (this.#streams.size > this.#maxStreams) this.#maxStreams = this.#streams.size;
    return record;
  }

  resetStream(record: StreamRecord, code: number): void {
    record.code = code;
    // While the host reads, nothing is written but for data that waits.
    if (this.#receiving) {
      host.streamStats(this.#id, record.id, stats);
      if (stats[kAvailable] === 0) {
        if (code === NGHTTP2_CANCEL) ArrayPrototypePush(this.#pendingResets, record.id);
        else this.#flushReset(record);
        return;
      }
    }
    if (this.#inScope && code === NGHTTP2_CANCEL) {
      ArrayPrototypePush(this.#pendingResets, record.id);
      return;
    }
    if (this.#inScope && code === NGHTTP2_REFUSED_STREAM) {
      this.#flushReset(record);
      return;
    }
    // RST_STREAM goes before all else that is queued, so that is written now, or once the write is over.
    if (this.sendPending() !== 0) ArrayPrototypePush(this.#pendingResets, record.id);
    else this.#flushReset(record);
  }

  #flushReset(record: StreamRecord): void {
    this.#takePendingReset(record.id);
    if (isDebug) debug(record, `sending rst_stream with code ${record.code}`);
    const scope = this.enter();
    host.reset(this.#id, record.id, record.code);
    this.leave(scope);
  }

  #takePendingReset(id: number): boolean {
    const resets = this.#pendingResets;
    for (let i = 0; i < resets.length; i++) {
      if (resets[i] === id) {
        ArrayPrototypeSplice(resets, i, 1);
        return true;
      }
    }
    return false;
  }

  destroyStream(record: StreamRecord): void {
    if (record.destroyed) return;
    record.destroyed = true;
    if (isDebug) debug(record, 'destroying stream');
    host.destroyStream(this.#id, record.id);
    // What was queued for it is still to be written after the read.
    if (this.#receiving) setNativeImmediate(() => this.#removeStream(record));
    else this.#removeStream(record);
  }

  #removeStream(record: StreamRecord): void {
    if (this.#takePendingReset(record.id)) this.#flushReset(record);
    const duration = now() - record.start;
    this.#averageDuration = duration / this.#streamCount;
    if (hasObserver('http2')) {
      host.streamStats(this.#id, record.id, stats);
      const { start } = record;
      const detail = {
        bytesRead: stats[kReceivedBytes],
        bytesWritten: stats[kSentBytes],
        id: record.id,
        timeToFirstByte: record.firstByte,
        timeToFirstByteSent: stats[kFirstByteSent],
        timeToFirstHeader: record.firstHeader,
      };
      setNativeImmediate(() => emitPerf('http2', 'Http2Stream', start, duration, detail));
    }
    if (isDebug) debug(this, `Removing stream: ${record.id}`);
    this.#streams.delete(record.id);
    host.forgetStream(this.#id, record.id);
    setNativeImmediate(() => enterFrom(kFromImmediate, () => {
      while (record.writes.length > 0) finishWrite(ArrayPrototypeShift(record.writes)!, UV_ECANCELED);
      if (isDebug) debug(record, 'tearing down stream');
      destroyNativeResource(record.made);
    }));
    this.#release();
  }
}

/** Node's handle of a session. */
class Http2Session {
  [owner_symbol]: object | undefined;
  declare ondone?: Callback | null;
  declare ongracefulclosecomplete?: Callback | null;
  chunksSentSinceLastWrite = 0;
  fields: Uint8Array;
  #connection: Connection;

  constructor(type: number) {
    this.#connection = new Connection(this, type);
    this.fields = this.#connection.fields;
  }

  origin(origins: string, _count: number): void {
    const connection = this.#connection;
    const scope = connection.enter();
    host.origin(connection.id, origins);
    connection.leave(scope);
  }

  altsvc(stream: number, origin: string, value: string): void {
    const connection = this.#connection;
    const scope = connection.enter();
    host.altsvc(connection.id, stream, origin, value);
    connection.leave(scope);
  }

  ping(payload: ArrayBufferView | undefined, callback: Callback): boolean {
    const sent = this.#connection.ping(payload ? bytesOf(payload) : undefined, callback);
    rethrow();
    return sent;
  }

  consume(stream: StreamHandle): void {
    this.#connection.consume(stream);
  }

  /** Takes bytes that were read before it had the socket. */
  receive(bytes: ArrayBufferView): void {
    this.#connection.read(bytesOf(bytes));
    rethrow();
  }

  destroy(code: number | undefined, socketClosed: boolean): void {
    this.#connection.close(code, socketClosed);
    rethrow();
  }

  goaway(code: number, lastStreamId: number, data?: ArrayBufferView): void {
    this.#connection.goaway(code, lastStreamId, data);
  }

  hasPendingData(): boolean {
    return this.#connection.hasPendingData();
  }

  settings(callback: Callback): boolean {
    const sent = this.#connection.settings(callback);
    rethrow();
    return sent;
  }

  /** A stream, or one of nghttp2's errors. Priorities are no more (RFC 9113). */
  request(headers: HeaderList, options: number, _parent?: number, _weight?: number, _exclusive?: boolean): Http2Stream | number {
    return this.#connection.request(headers, options);
  }

  setNextStreamID(id: number): boolean {
    return host.setNextStream(this.#connection.id, id);
  }

  setLocalWindowSize(size: number): number {
    return host.setWindow(this.#connection.id, size);
  }

  updateChunksSent(): number {
    this.chunksSentSinceLastWrite = this.#connection.chunksSent;
    return this.#connection.chunksSent;
  }

  refreshState(): void {
    host.state(this.#connection.id, sessionState);
  }

  localSettings(): void {
    host.readSettings(this.#connection.id, true, settingsBuffer);
  }

  remoteSettings(): void {
    host.readSettings(this.#connection.id, false, settingsBuffer);
  }

  setGracefulClose(): void {
    this.#connection.setGracefulClose();
  }

  getAsyncId(): number {
    return this.#connection.made.asyncId;
  }

  getProviderType(): string {
    return 'HTTP2SESSION';
  }
}
addHostClass(Http2Session);

/** Node's handle of a stream. */
class Http2Stream extends StreamBase {
  declare owner?: object;
  #connection: Connection;
  #record: StreamRecord;

  constructor(connection: Connection, id: number, writable: boolean) {
    super();
    this.#connection = connection;
    this.#record = new StreamRecord(id, this, writable, connection);
  }

  static record(stream: Http2Stream): StreamRecord {
    return stream.#record;
  }

  id(): number {
    return this.#record.id;
  }

  destroy(): void {
    this.#connection.destroyStream(this.#record);
    rethrow();
  }

  /** Priorities are no more (RFC 9113), so nghttp2 sends none. */
  priority(_parent: number, _weight: number, _exclusive: boolean, _silent: boolean): number {
    return 0;
  }

  pushPromise(headers: HeaderList, options: number): Http2Stream | number {
    return this.#connection.push(this.#record.id, headers, options);
  }

  info(headers: HeaderList): number {
    const connection = this.#connection;
    const scope = connection.enter();
    host.inform(connection.id, this.#record.id, headers[0]);
    connection.leave(scope);
    return 0;
  }

  trailers(headers: HeaderList): number {
    const connection = this.#connection;
    const scope = connection.enter();
    const result = host.sendTrailers(connection.id, this.#record.id, headers[0]);
    connection.leave(scope);
    return result;
  }

  respond(headers: HeaderList, options: number): number {
    const connection = this.#connection;
    const scope = connection.enter();
    const isEmpty = (options & STREAM_OPTION_EMPTY_PAYLOAD) !== 0;
    const result = host.respond(
      connection.id, this.#record.id, headers[0], isEmpty, (options & STREAM_OPTION_GET_TRAILERS) !== 0);
    connection.leave(scope);
    return result;
  }

  rstStream(code: number | undefined): void {
    this.#connection.resetStream(this.#record, code ?? 0);
    rethrow();
  }

  refreshState(): void {
    host.streamState(this.#connection.id, this.#record.id, streamState);
  }

  readStart(): number {
    const connection = this.#connection;
    const scope = connection.enter();
    if (isDebug) debug(this.#record, 'reading starting');
    host.setReading(connection.id, this.#record.id, true);
    connection.leave(scope);
    return 0;
  }

  readStop(): number {
    host.setReading(this.#connection.id, this.#record.id, false);
    return 0;
  }

  /** Ends within the call, which 1 says. */
  override shutdown(req: ShutdownWrap): number {
    return this.doShutdown(req);
  }

  doShutdown(_req: ShutdownWrap): number {
    const record = this.#record;
    if (record.destroyed) return UV_EPIPE;
    const connection = this.#connection;
    const scope = connection.enter();
    record.writable = false;
    if (isDebug) debug(record, 'writable side shutdown');
    host.endWrites(connection.id, record.id);
    connection.leave(scope);
    return 1;
  }

  doWrite(req: WriteWrap, buffers: Uint8Array[]): number {
    const record = this.#record;
    if (!record.writable || record.destroyed) return UV_EOF;
    const connection = this.#connection;
    const scope = connection.enter();
    ArrayPrototypePush(record.writes, req);
    const last = buffers.length - 1;
    if (last < 0) host.write(connection.id, record.id, new Uint8Array(0), true);
    for (let i = 0; i <= last; i++) host.write(connection.id, record.id, buffers[i], i === last);
    connection.leave(scope);
    return 0;
  }

  /** It ends with `destroy`. */
  close(_callback?: () => void): void {}

  getAsyncId(): number {
    return this.#record.made.asyncId;
  }

  getProviderType(): string {
    return 'HTTP2STREAM';
  }
}

/** `internalBinding('http2')`, in Node's order. */
const http2Binding = {
  sessionState,
  streamState,
  settingsBuffer,
  optionsBuffer,
  streamStats,
  sessionStats,
  kBitfield,
  kSessionPriorityListenerCount,
  kSessionFrameErrorListenerCount,
  kSessionMaxInvalidFrames,
  kSessionMaxRejectedStreams,
  kSessionUint8FieldCount,
  kSessionHasRemoteSettingsListeners,
  kSessionRemoteSettingsIsUpToDate,
  kSessionHasPingListeners,
  kSessionHasAltsvcListeners,
  nghttp2ErrorString,
  refreshDefaultSettings,
  packSettings,
  setCallbackFunctions,
  Http2Stream,
  Http2Session,
  nameForErrorCode,
  constants,
};

export { http2Binding, http2Binding as 'module.exports', Http2Session, Http2Stream };
export default http2Binding;
export type { HeaderList };
