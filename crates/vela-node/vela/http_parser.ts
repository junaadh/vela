// Ported from Node.js v26.12.1, src/node_http_parser.cc (MIT: see crates/vela-node/LICENSE).
// `internalBinding('http_parser')`: the parser is src/http_parser.rs, which stops wherever Node's
// calls back, and the callbacks are made here.

import {
  destroyNativeResource,
  enterNativeScope,
  leaveNativeScope,
  newNativeResource,
  type NativeResource,
} from 'node:internal/async_hooks';
import { FastBuffer } from 'node:internal/buffer';
import { getOptionValue } from 'node:internal/options';
import {
  close,
  create,
  createList,
  fail,
  finish,
  initialize,
  listActive,
  listAll,
  listExpired,
  listIdle,
  pause,
  remove,
  run,
  runRead,
} from 'vela:node/llhttp';
import { lastRead } from 'vela:node/net';
import type { StreamHandle } from 'vela:node/stream_wrap';

const {
  ArrayPrototypePop,
  ArrayPrototypePush,
  Error,
  Int32Array,
  ReflectApply,
  TypedArrayPrototypeSlice,
  Number,
} = primordials;

const { runJobs } = internalBinding('vela_loop');

const REQUEST = 1;
const RESPONSE = 2;
const kOnMessageBegin = 0;
const kOnHeaders = 1;
const kOnHeadersComplete = 2;
const kOnBody = 3;
const kOnMessageComplete = 4;
const kOnExecute = 5;
const kOnTimeout = 6;

const methods: string[] = [
  'DELETE', 'GET', 'HEAD', 'POST', 'PUT', 'CONNECT', 'OPTIONS', 'TRACE',
  'COPY', 'LOCK', 'MKCOL', 'MOVE', 'PROPFIND', 'PROPPATCH', 'SEARCH', 'UNLOCK',
  'BIND', 'REBIND', 'UNBIND', 'ACL', 'REPORT', 'MKACTIVITY', 'CHECKOUT', 'MERGE',
  'M-SEARCH', 'NOTIFY', 'SUBSCRIBE', 'UNSUBSCRIBE', 'PATCH', 'PURGE',
  'MKCALENDAR', 'LINK', 'UNLINK', 'SOURCE', 'QUERY',
];

const allMethods: string[] = [
  'DELETE', 'GET', 'HEAD', 'POST', 'PUT', 'CONNECT', 'OPTIONS', 'TRACE',
  'COPY', 'LOCK', 'MKCOL', 'MOVE', 'PROPFIND', 'PROPPATCH', 'SEARCH', 'UNLOCK',
  'BIND', 'REBIND', 'UNBIND', 'ACL', 'REPORT', 'MKACTIVITY', 'CHECKOUT', 'MERGE',
  'M-SEARCH', 'NOTIFY', 'SUBSCRIBE', 'UNSUBSCRIBE', 'PATCH', 'PURGE',
  'MKCALENDAR', 'LINK', 'UNLINK', 'SOURCE', 'PRI', 'DESCRIBE', 'ANNOUNCE',
  'SETUP', 'PLAY', 'PAUSE', 'TEARDOWN', 'GET_PARAMETER', 'SET_PARAMETER',
  'REDIRECT', 'RECORD', 'FLUSH', 'QUERY',
];

/** What `execute` gives for bytes that are not HTTP. */
interface ParseError extends Error {
  bytesParsed?: number;
  code?: string;
  reason?: string;
}

// What the host's parser stopped for (`Event` in src/http_parser.rs).
const kEventEnd = 0;
const kEventBegin = 1;
const kEventFlush = 2;
const kEventHeaders = 3;
const kEventBody = 4;
const kEventComplete = 5;
const kEventFailed = 6;
const kEventLimit = 7;

// What the host is asked for.
const kWantsBegin = 1;
const kWantsHeaders = 2;
const kNewData = 4;
const kTellsLimit = 8;

// Whose throw `fail` tells of.
const kDataCallback = 0;
const kHeadersCallback = 1;
const kCompleteCallback = 2;

// Where the host finds and leaves what `run` is about. A callback may run another parser, so nothing
// is read from it after one.
const info = new Int32Array(7);

/** The parsers of connection lists by the slot in their id, which the low bits are. */
const listed: (HTTPParser | undefined)[] = [];
const kSlots = 0xfffff;

type Callback = (this: never, ...args: never[]) => unknown;

class HTTPParser {
  static readonly REQUEST = REQUEST;
  static readonly RESPONSE = RESPONSE;
  static readonly kOnMessageBegin = kOnMessageBegin;
  static readonly kOnHeaders = kOnHeaders;
  static readonly kOnHeadersComplete = kOnHeadersComplete;
  static readonly kOnBody = kOnBody;
  static readonly kOnMessageComplete = kOnMessageComplete;
  static readonly kOnExecute = kOnExecute;
  static readonly kOnTimeout = kOnTimeout;
  static readonly kLenientNone = 0;
  static readonly kLenientHeaders = 1 << 0;
  static readonly kLenientChunkedLength = 1 << 1;
  static readonly kLenientKeepAlive = 1 << 2;
  static readonly kLenientTransferEncoding = 1 << 3;
  static readonly kLenientVersion = 1 << 4;
  static readonly kLenientDataAfterClose = 1 << 5;
  static readonly kLenientOptionalLFAfterCR = 1 << 6;
  static readonly kLenientOptionalCRLFAfterChunk = 1 << 7;
  static readonly kLenientOptionalCRBeforeLF = 1 << 8;
  static readonly kLenientSpacesAfterChunkSize = 1 << 9;
  static readonly kLenientHeaderValueRelaxed = 1 << 10;
  static readonly kLenientAll = (1 << 10) - 1;

  [slot: number]: Callback | null | undefined;
  declare maxHeaderPairs?: number;

  #id = create();
  #made: NativeResource | undefined = undefined;
  #isRequest = true;
  #removed = false;
  #stream: StreamHandle | undefined = undefined;
  /** What `getCurrentBuffer` copies: true for the event loop's last read. */
  #current: Uint8Array | boolean = false;

  /** The host's number for it. */
  static idOf(parser: HTTPParser): number {
    return parser.#id;
  }

  initialize(type: number, resource: object, maxHeaderSize = 0, lenient = 0, list?: ConnectionsList | null): void {
    if (this.#made !== undefined) destroyNativeResource(this.#made);
    this.#isRequest = type === REQUEST;
    this.#removed = false;
    this.#made = newNativeResource(resource, this.#isRequest ? 'HTTPINCOMINGMESSAGE' : 'HTTPCLIENTREQUEST');
    const id = this.#id;
    const max = maxHeaderSize === 0 ? Number(getOptionValue('--max-http-header-size')) : maxHeaderSize;
    initialize(id, this.#isRequest, max, lenient, list ? ConnectionsList.idOf(list) : 0);
    listed[id & kSlots] = list ? this : undefined;
  }

  close(): void {
    const id = this.#id;
    if (id === 0) return;
    this.unconsume();
    this.#id = 0;
    listed[id & kSlots] = undefined;
    close(id);
  }

  free(): void {
    if (this.#made === undefined) return;
    destroyNativeResource(this.#made);
    this.#made = undefined;
  }

  remove(): void {
    this.#removed = true;
    listed[this.#id & kSlots] = undefined;
    remove(this.#id);
  }

  execute(buffer: Uint8Array): number | ParseError | undefined {
    return this.#execute(buffer);
  }

  finish(): ParseError | undefined {
    const result = this.#execute(undefined);
    return typeof result === 'number' ? undefined : result;
  }

  pause(): void {
    pause(this.#id, true);
  }

  resume(): void {
    pause(this.#id, false);
  }

  /** From now on it reads `stream` itself, and only tells `kOnExecute` how that went. */
  consume(stream: StreamHandle): void {
    this.unconsume();
    this.#stream = stream;
    stream.consume?.((bytes) => this.#read(bytes));
  }

  unconsume(): void {
    this.#stream?.consume?.(undefined);
    this.#stream = undefined;
  }

  getCurrentBuffer(): Uint8Array {
    const current = this.#current;
    if (current === false) return new FastBuffer(0);
    return new FastBuffer(current === true ? lastRead() : TypedArrayPrototypeSlice(current).buffer);
  }

  getAsyncId(): number {
    return this.#made === undefined ? -1 : this.#made.asyncId;
  }

  /** `bytes` came to the stream it consumes; without them they are where the event loop read them. */
  #read(bytes: Uint8Array | undefined): void {
    const result = this.#execute(bytes ?? true, true);
    const callback = this[kOnExecute];
    if (typeof callback !== 'function') return;
    this.#current = bytes ?? true;
    this.#call(callback, [result], kDataCallback);
    this.#current = false;
  }

  #call(callback: Callback, args: unknown[], which: number): unknown {
    enterNativeScope(this.#made, this);
    let failed = true;
    try {
      const result = ReflectApply(callback, this, args);
      failed = false;
      return result;
    } finally {
      leaveNativeScope(failed);
      if (failed) {
        this.#current = false;
        fail(this.#id, which);
      }
    }
  }

  /** `maxHeaderPairs`, which is asked for once for a request's headers and once for its trailers. */
  #limit(): unknown {
    let failed = true;
    try {
      const max = this.maxHeaderPairs;
      failed = false;
      return max;
    } finally {
      if (failed) {
        this.#current = false;
        fail(this.#id, kDataCallback);
      }
    }
  }

  #flush(headers: unknown[], jobs: boolean): void {
    const url = ArrayPrototypePop(headers);
    const callback = this[kOnHeaders];
    if (typeof callback !== 'function') return;
    this.#call(callback, [headers, this.#isRequest ? url : ''], kDataCallback);
    if (jobs) runJobs();
  }

  /** Parses `data`, or with `undefined` tells of the end. With `jobs` no JavaScript is below. */
  #execute(data: Uint8Array | true | undefined, jobs = false): number | ParseError | undefined {
    this.#current = data ?? false;
    let at = 0;
    let answer = 0;
    let wants = kNewData;
    if (typeof this[kOnMessageBegin] === 'function') wants |= kWantsBegin;
    if (typeof this[kOnHeaders] === 'function') wants |= kWantsHeaders;
    for (;;) {
      const id = this.#id;
      const found = data === true ? runRead(id, this, info, at, wants, answer) :
        data === undefined ? finish(id, this, info, wants, answer) :
          run(id, this, info, at, wants, answer, data);
      // The host has no parser that was closed.
      if (id === 0 || found === false) {
        this.#current = false;
        return data === undefined ? undefined : at;
      }
      const kind = info[0];
      at = info[1];
      wants &= ~(kNewData | kTellsLimit);
      switch (kind) {
        case kEventBegin: {
          const callback = this[kOnMessageBegin];
          if (typeof callback === 'function' && !this.#removed) this.#call(callback, [], kDataCallback);
          break;
        }
        case kEventLimit: {
          const max = this.#limit();
          answer = typeof max === 'number' && max > 0 ? (max < 0x7fffffff ? max : 0x7fffffff) : 0;
          wants |= kTellsLimit;
          break;
        }
        case kEventFlush:
          if (!this.#removed) this.#flush(found as unknown[], jobs);
          break;
        case kEventHeaders: {
          const callback = this[kOnHeadersComplete];
          answer = 0;
          if (typeof callback !== 'function' || this.#removed) break;
          const major = info[2];
          const minor = info[3];
          const number = info[4];
          const flags = info[5];
          let headers = found as unknown[] | undefined;
          let line: unknown;
          if (info[6] !== 0) {
            line = this.#isRequest ? undefined : headers![headers!.length - 1];
            this.#flush(headers!, jobs);
            headers = undefined;
          } else {
            line = ArrayPrototypePop(headers!);
          }
          const upgrade = (flags & 1) !== 0;
          const keepAlive = (flags & 2) !== 0;
          const args = this.#isRequest ?
            [major, minor, headers, number, line, undefined, undefined, upgrade, keepAlive] :
            [major, minor, headers, undefined, undefined, number, line, upgrade, keepAlive];
          answer = Number(this.#call(callback, args, kHeadersCallback)) | 0;
          break;
        }
        case kEventBody: {
          const from = info[2];
          const callback = this[kOnBody];
          if (typeof callback !== 'function' || this.#removed) break;
          const body = found === undefined ? TypedArrayPrototypeSlice(data as Uint8Array, from, at).buffer : found as ArrayBuffer;
          this.#call(callback, [new FastBuffer(body)], kDataCallback);
          if (jobs) runJobs();
          break;
        }
        case kEventComplete: {
          const over = info[2] !== 0;
          const callback = this[kOnMessageComplete];
          if (typeof callback === 'function' && !this.#removed) this.#call(callback, [], kCompleteCallback);
          if (data !== undefined && !over) break;
          this.#current = false;
          // The end is told once.
          return data === undefined ? undefined : at;
        }
        case kEventFailed: {
          this.#current = false;
          const error: ParseError = new Error('Parse Error');
          error.bytesParsed = at;
          error.code = (found as string[])[0];
          error.reason = (found as string[])[1];
          return error;
        }
        default:
          this.#current = false;
          return data === undefined ? undefined : at;
      }
    }
  }
}

function parsersOf(ids: number[]): HTTPParser[] {
  const parsers: HTTPParser[] = [];
  for (let i = 0; i < ids.length; i++) {
    const parser = listed[ids[i] & kSlots];
    if (parser !== undefined) ArrayPrototypePush(parsers, parser);
  }
  return parsers;
}

/** The connections of a server. */
class ConnectionsList {
  #id = createList();

  static idOf(list: ConnectionsList): number {
    return list.#id;
  }

  all(): HTTPParser[] {
    return parsersOf(listAll(this.#id));
  }

  idle(): HTTPParser[] {
    return parsersOf(listIdle(this.#id));
  }

  active(): HTTPParser[] {
    return parsersOf(listActive(this.#id));
  }

  /** Those that took longer than so many milliseconds, which are active no more. */
  expired(headersTimeout: number, requestTimeout: number): HTTPParser[] {
    return parsersOf(listExpired(this.#id, headersTimeout, requestTimeout));
  }
}

/** The binding. It can be changed: a test replaces `HTTPParser` before `_http_common` reads it. */
const httpParser = { methods, allMethods, HTTPParser, ConnectionsList };

export { ConnectionsList, HTTPParser, allMethods, httpParser, methods };
export type { ParseError };
