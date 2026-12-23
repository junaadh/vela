// Ported from Node.js v26.12.1, lib/http.js and lib/_http_*.js (MIT: see crates/vela-node/LICENSE).
// This is `internal/http`. `node:http` and `_http_*` re-export it.

import { Buffer } from 'node:buffer';
import EventEmitter, { type EventEmitter as Emitter } from 'node:events';
import { asyncIdSymbol } from 'node:internal/async_hooks';
import net, { Server as NetServer, type Socket as NetSocket } from 'node:net';
import { Readable, Writable } from 'node:stream';
import { clearInterval, setInterval } from 'node:timers';
import { URL } from 'node:url';
import { getDefaultHighWaterMark } from 'node:internal/streams/state';
import { getOptionValue } from 'node:internal/options';
import type { AbortSignal } from 'node:internal/abort_controller';
import { AbortError, codes } from 'node:internal/errors';
import { addAbortListener } from 'node:internal/events/abort_listener';
import {
  validateBoolean,
  validateFunction,
  validateInteger,
  validateLinkHeaderValue,
  validateNumber,
  validateObject,
  validateOneOf,
  validateString,
} from 'node:internal/validators';
import { TIMEOUT_MAX } from 'node:internal/timers';

const {
  ArrayIsArray,
  ArrayPrototypeIndexOf,
  ArrayPrototypeJoin,
  ArrayPrototypeMap,
  ArrayPrototypePush,
  ArrayPrototypeSlice,
  Date,
  DatePrototypeToUTCString,
  Error,
  Number,
  MathFloor,
  NumberIsFinite,
  NumberIsNaN,
  NumberParseInt,
  ObjectAssign,
  ObjectCreate,
  ObjectDefineProperty,
  ObjectKeys,
  ReflectConstruct,
  RegExpPrototypeExec,
  SafeSet,
  SafeWeakMap,
  String,
  StringPrototypeSlice,
  StringPrototypeSplit,
  StringPrototypeToLowerCase,
  StringPrototypeToUpperCase,
  StringPrototypeTrim,
  SymbolDispose,
} = primordials;

const {
  ERR_HTTP_BODY_NOT_ALLOWED,
  ERR_HTTP_CONTENT_LENGTH_MISMATCH,
  ERR_HTTP_HEADERS_SENT,
  ERR_HTTP_INVALID_HEADER_VALUE,
  ERR_HTTP_INVALID_STATUS_CODE,
  ERR_HTTP_REQUEST_TIMEOUT,
  ERR_HTTP_SOCKET_ASSIGNED,
  ERR_HTTP_SOCKET_ENCODING,
  ERR_INVALID_ARG_TYPE,
  ERR_INVALID_ARG_VALUE,
  ERR_INVALID_CHAR,
  ERR_INVALID_HTTP_TOKEN,
  ERR_INVALID_PROTOCOL,
  ERR_OUT_OF_RANGE,
  ERR_UNESCAPED_CHARACTERS,
} = codes;

const METHODS: string[] = [
  'ACL', 'BIND', 'CHECKOUT', 'CONNECT', 'COPY', 'DELETE', 'GET', 'HEAD',
  'LINK', 'LOCK', 'M-SEARCH', 'MERGE', 'MKACTIVITY', 'MKCALENDAR', 'MKCOL',
  'MOVE', 'NOTIFY', 'OPTIONS', 'PATCH', 'POST', 'PROPFIND', 'PROPPATCH',
  'PURGE', 'PUT', 'QUERY', 'REBIND', 'REPORT', 'SEARCH', 'SOURCE', 'SUBSCRIBE',
  'TRACE', 'UNBIND', 'UNLINK', 'UNLOCK', 'UNSUBSCRIBE',
];

const STATUS_CODES: Record<number, string> = {
  100: 'Continue',
  101: 'Switching Protocols',
  102: 'Processing',
  103: 'Early Hints',
  200: 'OK',
  201: 'Created',
  202: 'Accepted',
  203: 'Non-Authoritative Information',
  204: 'No Content',
  205: 'Reset Content',
  206: 'Partial Content',
  207: 'Multi-Status',
  208: 'Already Reported',
  226: 'IM Used',
  300: 'Multiple Choices',
  301: 'Moved Permanently',
  302: 'Found',
  303: 'See Other',
  304: 'Not Modified',
  305: 'Use Proxy',
  307: 'Temporary Redirect',
  308: 'Permanent Redirect',
  400: 'Bad Request',
  401: 'Unauthorized',
  402: 'Payment Required',
  403: 'Forbidden',
  404: 'Not Found',
  405: 'Method Not Allowed',
  406: 'Not Acceptable',
  407: 'Proxy Authentication Required',
  408: 'Request Timeout',
  409: 'Conflict',
  410: 'Gone',
  411: 'Length Required',
  412: 'Precondition Failed',
  413: 'Payload Too Large',
  414: 'URI Too Long',
  415: 'Unsupported Media Type',
  416: 'Range Not Satisfiable',
  417: 'Expectation Failed',
  418: "I'm a Teapot",
  421: 'Misdirected Request',
  422: 'Unprocessable Entity',
  423: 'Locked',
  424: 'Failed Dependency',
  425: 'Too Early',
  426: 'Upgrade Required',
  428: 'Precondition Required',
  429: 'Too Many Requests',
  431: 'Request Header Fields Too Large',
  451: 'Unavailable For Legal Reasons',
  500: 'Internal Server Error',
  501: 'Not Implemented',
  502: 'Bad Gateway',
  503: 'Service Unavailable',
  504: 'Gateway Timeout',
  505: 'HTTP Version Not Supported',
  506: 'Variant Also Negotiates',
  507: 'Insufficient Storage',
  508: 'Loop Detected',
  509: 'Bandwidth Limit Exceeded',
  510: 'Not Extended',
  511: 'Network Authentication Required',
};

const maxHeaderSize = (() => {
  const value = getOptionValue('--max-http-header-size');
  const size = typeof value === 'number' ? value : Number(value);
  return Number.isFinite(size) && size > 0 ? size : 16384;
})();
const MAX_HEADER_PAIRS = 2000;

const tokenRegExp = /^[\^_`a-zA-Z\-0-9!#$%&'*+.|~]+$/;
const headerCharRegExp = /[^\t\x20-\x7e\x80-\xff]/;
const relaxedHeaderCharRegExp = /[\x00\x0a\x0d]|[^\x00-\xff]/;

function checkIsHttpToken(val: string): boolean {
  return RegExpPrototypeExec(tokenRegExp, val) !== null;
}

type ParseError = Error & {
  code: string;
  reason: string;
  bytesParsed: number;
  rawPacket?: Buffer;
};

function createParseError(
  code: string,
  reason: string,
  bytesParsed: number,
  eof = false,
): ParseError {
  // `parser.finish()` leaves the message as `Parse Error`. `parser.execute()`
  // goes through `prepareError`, which appends the reason.
  const err = new Error(eof || reason.length === 0 ? 'Parse Error' : `Parse Error: ${reason}`) as ParseError;
  err.code = code;
  err.reason = reason;
  err.bytesParsed = bytesParsed;
  return err;
}

function startsWithAt(value: string, prefix: string): boolean {
  if (prefix.length > value.length) return false;
  return StringPrototypeSlice(value, 0, prefix.length) === prefix;
}

// llhttp accepts a method only when it matches a known name. A lone `F` is
// also held until the next byte, even though no method starts with `F`.
function methodPrefixAllowed(prefix: string): boolean {
  if (prefix === 'F') return true;
  // `PRI` is a parser method, but Node leaves it out of `http.METHODS`.
  if (startsWithAt('PRI', prefix)) return true;
  for (let i = 0; i < METHODS.length; i++) {
    if (startsWithAt(METHODS[i], prefix)) return true;
  }
  return false;
}

function methodKnown(method: string): boolean {
  if (method === 'PRI') return true;
  for (let i = 0; i < METHODS.length; i++) {
    if (METHODS[i] === method) return true;
  }
  return false;
}

const RESPONSE_PREFIXES = ['HTTP/', 'RTSP/', 'ICE/'];

function responsePrefixState(text: string): 'need' | 'ok' | 'bad' {
  for (let i = 0; i < RESPONSE_PREFIXES.length; i++) {
    const prefix = RESPONSE_PREFIXES[i];
    if (startsWithAt(prefix, text) || startsWithAt(text, prefix)) return text.length < prefix.length ? 'need' : 'ok';
  }
  return 'bad';
}

function checkInvalidHeaderChar(val: string, lenient = false): boolean {
  const regex = lenient ? relaxedHeaderCharRegExp : headerCharRegExp;
  return RegExpPrototypeExec(regex, val) !== null;
}

function validateHeaderName(name: string, label?: string): void {
  if (typeof name !== 'string' || !name || !checkIsHttpToken(name)) {
    throw new ERR_INVALID_HTTP_TOKEN(label || 'Header name', name);
  }
}

function validateHeaderValue(name: string, value: unknown, lenient = false): void {
  if (value === undefined) {
    throw new ERR_HTTP_INVALID_HEADER_VALUE(value, name);
  }
  // `RegExp.prototype.test` throws on a symbol, so validation rejects it.
  if (typeof value === 'symbol' || checkInvalidHeaderChar(String(value), lenient)) {
    if (typeof value === 'symbol') {
      throw new TypeError('Cannot convert a Symbol value to a string');
    }
    throw new ERR_INVALID_CHAR('header content', name);
  }
}

function informationHeader(name: string, value: HeaderValue, lenient: boolean): string {
  validateHeaderName(name);
  validateHeaderValue(name, value, lenient);
  return `${name}: ${value}\r\n`;
}

function isValidHeaderName(name: unknown): boolean {
  return typeof name === 'string' && checkIsHttpToken(name);
}

function isValidHeaderValue(value: unknown, options?: { httpValidation?: string }): boolean {
  let lenient = false;
  if (options !== undefined) {
    validateObject(options, 'options');
    const httpValidation = options.httpValidation;
    if (httpValidation === 'relaxed') {
      lenient = true;
    } else if (httpValidation !== undefined && httpValidation !== 'strict') {
      validateOneOf(httpValidation, 'options.httpValidation', ['strict', 'relaxed']);
    }
  }
  if (value === undefined || typeof value === 'symbol') {
    return false;
  }
  return !checkInvalidHeaderChar(String(value), lenient);
}

const INVALID_PATH_REGEX = /[^\u0021-\u00ff]/;
const RE_CONN_CLOSE = /(?:^|\W)close(?:$|\W)/i;
const RE_TE_CHUNKED = /(?:^|\W)chunked(?:$|\W)/i;

type SocketInstance = NetSocket;

/** A kept connection serves something else now: hooks see a new resource. */
function asyncResetHandle(socket: SocketInstance): void {
  const handle = socket._handle;
  if (handle !== null && handle.asyncReset !== undefined && handle.getAsyncId !== undefined) {
    handle.asyncReset();
    socket[asyncIdSymbol] = handle.getAsyncId();
  }
}

type HeaderValue = string | number | readonly string[];
type OutHeaders = Record<string, [string, HeaderValue]>;

const kOutHeaders: unique symbol = Symbol('kOutHeaders') as typeof kOutHeaders;
const kHighWaterMark: unique symbol = Symbol('kHighWaterMark') as typeof kHighWaterMark;
const kConnectionsCheckingInterval: unique symbol = Symbol('kConnectionsCheckingInterval') as typeof kConnectionsCheckingInterval;

function hasPendingRead(socket: SocketInstance): boolean {
  if (socket.connecting) return false;
  const handle = socket._handle as { hasPendingRead?: () => boolean } | null;
  return typeof handle?.hasPendingRead === 'function' && handle.hasPendingRead() === true;
}

interface ConnTimeout {
  lastMessageStart: number;
  headersCompleted: boolean;
  receivedData: boolean;
  active: boolean;
}

interface HttpServerState {
  activeSockets: Set<SocketInstance>;
  idleSockets: Set<SocketInstance>;
  timeouts: Map<SocketInstance, ConnTimeout>;
  connectionsTimer: ReturnType<typeof setInterval> | undefined;
  closingHttp: boolean;
  IncomingMessage: new (socket?: SocketInstance) => IncomingMessage;
  ServerResponse: new (req: IncomingMessage) => ServerResponse;
}

const httpServers = new SafeWeakMap<object, HttpServerState>();

function httpServerState(self: object): HttpServerState {
  const state = httpServers.get(self);
  if (state === undefined) {
    throw new TypeError('HTTP server is not initialized');
  }
  return state;
}

const kFirstWins = 0;
const kJoinComma = 1;
const kJoinSemicolon = 2;
const kArray = 3;

const knownHeaderMerge: Record<string, number> = ObjectAssign(ObjectCreate(null), {
  age: kFirstWins,
  host: kFirstWins,
  from: kFirstWins,
  etag: kFirstWins,
  server: kFirstWins,
  referer: kFirstWins,
  expires: kFirstWins,
  location: kFirstWins,
  'user-agent': kFirstWins,
  'retry-after': kFirstWins,
  'content-type': kFirstWins,
  'max-forwards': kFirstWins,
  authorization: kFirstWins,
  'last-modified': kFirstWins,
  'content-length': kFirstWins,
  'if-modified-since': kFirstWins,
  'proxy-authorization': kFirstWins,
  'if-unmodified-since': kFirstWins,
  date: kJoinComma,
  vary: kJoinComma,
  origin: kJoinComma,
  expect: kJoinComma,
  accept: kJoinComma,
  upgrade: kJoinComma,
  'if-match': kJoinComma,
  connection: kJoinComma,
  'cache-control': kJoinComma,
  'if-none-match': kJoinComma,
  'accept-encoding': kJoinComma,
  'accept-language': kJoinComma,
  'x-forwarded-for': kJoinComma,
  'content-encoding': kJoinComma,
  'x-forwarded-host': kJoinComma,
  'transfer-encoding': kJoinComma,
  'x-forwarded-proto': kJoinComma,
  cookie: kJoinSemicolon,
  'set-cookie': kArray,
});

function addHeaderLine(
  dest: Record<string, string | string[] | undefined>,
  field: string,
  value: string | undefined,
  joinDuplicateHeaders: boolean,
): void {
  const lower = StringPrototypeToLowerCase(field);
  const merge = knownHeaderMerge[lower] ?? kJoinComma;
  const key = knownHeaderMerge[lower] === undefined ? lower : lower;
  if (merge === kJoinComma || merge === kJoinSemicolon) {
    if (typeof dest[key] === 'string') {
      dest[key] += (merge === kJoinComma ? ', ' : '; ') + String(value);
    } else {
      dest[key] = value;
    }
  } else if (merge === kArray) {
    const existing = dest['set-cookie'];
    if (ArrayIsArray(existing)) {
      ArrayPrototypePush(existing, value as string);
    } else {
      dest['set-cookie'] = [value as string];
    }
  } else if (joinDuplicateHeaders) {
    if (dest[key] === undefined) {
      dest[key] = value;
    } else {
      dest[key] += ', ' + String(value);
    }
  } else if (dest[key] === undefined) {
    dest[key] = value;
  }
}

class IncomingMessage extends Readable {
  httpVersionMajor = 1;
  httpVersionMinor = 1;
  httpVersion = '1.1';
  complete = false;
  headers: Record<string, string | string[]> = {};
  headersDistinct: Record<string, string[]> = ObjectCreate(null);
  rawHeaders: string[] = [];
  trailers: Record<string, string> = {};
  trailersDistinct: Record<string, string[]> = ObjectCreate(null);
  rawTrailers: string[] = [];
  aborted = false;
  upgrade = false;
  url = '';
  method: string | null = null;
  statusCode: number | null = null;
  statusMessage: string | null = null;
  socket: SocketInstance | undefined;
  req: ClientRequest | null = null;
  _dumped = false;
  joinDuplicateHeaders = false;

  get connection(): SocketInstance | undefined {
    return this.socket;
  }

  set connection(val: SocketInstance | undefined) {
    this.socket = val;
  }

  constructor(socket?: SocketInstance) {
    super();
    this.socket = socket;
    if (socket) {
      const hwm = socket.readableHighWaterMark;
      if (typeof hwm === 'number' && this._readableState.highWaterMark !== hwm) {
        this._readableState.highWaterMark = hwm;
      }
    }
  }

  /** Whether this message stopped its socket: nobody read what had arrived. */
  #stoppedSocket = false;
  /** Whether anything asked for the body. */
  _consumed = false;

  // The parser on the socket pushes the body. A full buffer stops the socket (Node's
  // `readStop` in _http_common.js), and reading, or the message's end, starts it again.
  _read(): void {
    this._consumed = true;
    this._startSocket();
  }

  _pushBody(chunk: Buffer): void {
    if (!this.push(chunk) && this.socket && !this.#stoppedSocket) {
      this.#stoppedSocket = true;
      this.socket.pause();
    }
  }

  _startSocket(): void {
    if (!this.#stoppedSocket) return;
    this.#stoppedSocket = false;
    this.socket?.resume();
  }

  _dump(): void {
    if (this._dumped) return;
    this._dumped = true;
    this.removeAllListeners('data');
    this.resume();
  }

  setTimeout(msecs: number, callback?: () => void): this {
    if (callback) {
      this.on('timeout', callback);
    }
    if (this.socket) setSocketTimeout(this.socket, msecs);
    return this;
  }

  _addHeaderLine(field: string, value: string, dest?: Record<string, string | string[] | undefined>): void {
    if (dest === undefined) {
      ArrayPrototypePush(this.rawHeaders, field, value);
      const key = StringPrototypeToLowerCase(field);
      if (this.headersDistinct[key] === undefined) {
        this.headersDistinct[key] = [value];
      } else {
        ArrayPrototypePush(this.headersDistinct[key], value);
      }
      dest = this.headers;
    }
    addHeaderLine(dest, field, value, this.joinDuplicateHeaders);
  }

  _addHeaderLineDistinct(field: string, value: string, dest: Record<string, string[]>): void {
    const key = StringPrototypeToLowerCase(field);
    if (!dest[key]) {
      dest[key] = [value];
    } else {
      ArrayPrototypePush(dest[key], value);
    }
  }
}

class OutgoingMessage extends Writable {
  headersSent = false;
  // `on-finished` (what `send` uses) treats a missing `finished` as already
  // done and destroys the file stream before a byte is written. Node
  // initializes this to false and sets it true inside `end()`.
  finished = false;
  get writableLength(): number {
    let body = super.writableLength;
    for (let i = 0; i < this.#chunkedPending.length; i++) {
      body += this.#chunkedPending[i].length;
    }
    let framed = body;
    if (body !== 0 && this.chunkedEncoding) {
      framed += body.toString(16).length + 4;
    }
    if (!this._headerSent && this._header !== null) {
      framed += this._header.length;
    }
    const socketLen = this.socket ? this.socket.writableLength : 0;
    return framed + socketLen;
  }
  sendDate = false;
  chunkedEncoding = false;
  useChunkedEncodingByDefault = true;
  shouldKeepAlive = true;
  // Node closes the socket after this message when the body cannot be delimited,
  // even if the Connection header still says keep-alive.
  _last = false;
  /** Milliseconds the server keeps an idle connection, for the `Keep-Alive` header. */
  _keepAliveTimeout = 0;
  _maxRequestsPerSocket = 0;
  /** False once the program set its own `Keep-Alive` header. */
  _defaultKeepAlive = true;
  /** This response is the last one `maxRequestsPerSocket` allows on its connection. */
  maxRequestsOnConnectionReached = false;
  _removedConnection = false;
  _removedContLen = false;
  _removedTE = false;
  socket: SocketInstance | null = null;
  connection: SocketInstance | null = null;
  _header: string | null = null;
  _headerSent = false;
  _hasBody = true;
  _headers: OutHeaders = ObjectCreate(null);
  [kOutHeaders]: OutHeaders | null;
  [kHighWaterMark]: number;
  _trailers: [string, string][] = [];
  outputSize = 0;
  _contentLength: number | null = null;
  _implicitHeaderSent = false;
  httpValidation: string | undefined;
  insecureHTTPParser: boolean | undefined;
  rejectNonStandardBodyWrites = false;
  strictContentLength = false;
  req: IncomingMessage | undefined;
  #bytesWritten = 0;
  /** `end` worked out the `Content-Length`: it goes after the `Connection` header. */
  #ownLength = false;
  #uncorkScheduled = false;
  #hadBodyWrite = false;
  // Wire order, including a repeated name after another header. The map groups
  // duplicates, which would reorder `foo, test, foo`.
  #headerLines: [string, string][] = [];
  #uniqueHeaders: Set<string> | null = null;
  // Chunked body bytes wait here so `end()` can send the last chunk and the
  // terminating chunk in one write. A write from an earlier turn is flushed
  // when the message uncorks.
  #chunkedPending: Buffer[] = [];
  #pendingOutput: Array<{ data: Buffer; callback: (err?: Error | null) => void; finishing: boolean }> = [];

  constructor() {
    super({ autoDestroy: false });
    this[kOutHeaders] = this._headers;
    this[kHighWaterMark] = getDefaultHighWaterMark();
  }

  _renderHeaders(): Record<string, HeaderValue> {
    if (this._header) {
      throw new ERR_HTTP_HEADERS_SENT('render');
    }
    const headersMap = this[kOutHeaders];
    const headers: Record<string, HeaderValue> = {};
    if (headersMap) {
      const keys = ObjectKeys(headersMap);
      for (let i = 0; i < keys.length; i++) {
        const entry = headersMap[keys[i]];
        headers[entry[0]] = entry[1];
      }
    }
    return headers;
  }

  // Same-turn writes are one chunk. `end()` uncorks before it returns, so
  // `writableCorked` is 0 afterwards and a later `end()` is its own chunk.
  _isLenientHeaderValidation(): boolean {
    if (this.httpValidation !== undefined) {
      return this.httpValidation !== 'strict';
    }
    const server = this.req?.socket?.server as {
      httpValidation?: string;
      insecureHTTPParser?: boolean;
    } | null | undefined;
    if (server?.httpValidation !== undefined) {
      return server.httpValidation !== 'strict';
    }
    if (typeof this.insecureHTTPParser === 'boolean') {
      return this.insecureHTTPParser;
    }
    if (typeof server?.insecureHTTPParser === 'boolean') {
      return server.insecureHTTPParser;
    }
    return false;
  }

  write(chunk?: unknown, encoding?: unknown, cb?: unknown): boolean {
    // Headers go out with the first write, so a later `setHeader` must throw
    // even while this write is still corked.
    if (!this.headersSent) {
      this._implicitHeader();
    }
    if (!this._hasBody) {
      if (this.rejectNonStandardBodyWrites) {
        throw new ERR_HTTP_BODY_NOT_ALLOWED();
      }
      const callback = typeof encoding === 'function' ? encoding : cb;
      if (typeof callback === 'function') {
        process.nextTick(callback as () => void);
      }
      return true;
    }
    if (this.strictContentLength) {
      const len = typeof chunk === 'string'
        ? Buffer.byteLength(chunk, typeof encoding === 'string' ? encoding : 'utf8')
        : Buffer.isBuffer(chunk) || chunk instanceof Uint8Array
          ? chunk.byteLength
          : Buffer.byteLength(String(chunk));
      if (
        this._contentLength != null &&
        this._hasBody &&
        !this._removedContLen &&
        !this.chunkedEncoding &&
        this._headers['transfer-encoding'] === undefined &&
        this.#bytesWritten + len > this._contentLength
      ) {
        throw new ERR_HTTP_CONTENT_LENGTH_MISMATCH(len + this.#bytesWritten, this._contentLength);
      }
      this.#bytesWritten += len;
    }
    this.#hadBodyWrite = true;
    const chunkLen = typeof chunk === 'string'
      ? Buffer.byteLength(chunk, typeof encoding === 'string' ? encoding : 'utf8')
      : Buffer.isBuffer(chunk) || chunk instanceof Uint8Array
        ? chunk.byteLength
        : chunk == null
          ? 0
          : Buffer.byteLength(String(chunk));
    if (!this.socket) {
      this.outputSize += chunkLen;
    }
    const already = this.writableCorked > 0;
    if (!already) this.cork();
    try {
      return super.write(chunk as never, encoding as never, cb as never);
    } finally {
      // Also when `write` throws (unknown encoding): otherwise the message stays
      // corked and a later `end()` flushes into the same chunk.
      if (!already) this.#scheduleUncork();
    }
  }

  end(chunk?: unknown, encoding?: unknown, cb?: unknown): this {
    // Node's `end(chunk)` with no earlier write knows the body length before
    // headers go out, so it sends Content-Length instead of chunked encoding.
    if (
      !this.#hadBodyWrite &&
      !this.headersSent &&
      this._header === null &&
      this._hasBody &&
      chunk !== undefined &&
      chunk !== null &&
      typeof chunk !== 'function' &&
      typeof encoding !== 'function' &&
      this._headers['content-length'] === undefined &&
      this._headers['transfer-encoding'] === undefined &&
      this._headers['trailer'] === undefined &&
      this.useChunkedEncodingByDefault &&
      !this._removedContLen
    ) {
      const len = Buffer.isBuffer(chunk)
        ? chunk.length
        : Buffer.byteLength(String(chunk), typeof encoding === 'string' ? encoding : 'utf8');
      this.#putHeader('Content-Length', String(len));
      this.#ownLength = true;
      this._contentLength = len;
      this.chunkedEncoding = false;
      this.useChunkedEncodingByDefault = false;
    } else if (
      !this.#hadBodyWrite &&
      !this.headersSent &&
      this._header === null &&
      this._hasBody &&
      chunk !== undefined &&
      chunk !== null &&
      typeof chunk !== 'function' &&
      typeof encoding !== 'function' &&
      this._headers['trailer'] !== undefined
    ) {
      // Trailers are only legal on a chunked body, even when `end(chunk)`
      // already knows the length.
      const len = Buffer.isBuffer(chunk)
        ? chunk.length
        : Buffer.byteLength(String(chunk), typeof encoding === 'string' ? encoding : 'utf8');
      this._contentLength = len;
    }
    let pending = 0;
    if (this.strictContentLength && chunk !== undefined && chunk !== null && typeof chunk !== 'function' && typeof encoding !== 'function') {
      pending = typeof chunk === 'string'
        ? Buffer.byteLength(chunk, typeof encoding === 'string' ? encoding : 'utf8')
        : Buffer.isBuffer(chunk) || chunk instanceof Uint8Array
          ? chunk.byteLength
          : Buffer.byteLength(String(chunk));
    }
    if (
      this.strictContentLength &&
      this._contentLength != null &&
      this._hasBody &&
      !this._removedContLen &&
      !this.chunkedEncoding &&
      this._headers['transfer-encoding'] === undefined &&
      this.#bytesWritten + pending !== this._contentLength
    ) {
      throw new ERR_HTTP_CONTENT_LENGTH_MISMATCH(this.#bytesWritten + pending, this._contentLength);
    }
    // Writable.end writes through the internal path, not `this.write`, so a
    // message with no socket has to count that chunk here.
    if (
      !this.socket &&
      chunk !== undefined &&
      chunk !== null &&
      typeof chunk !== 'function' &&
      typeof encoding !== 'function'
    ) {
      this.outputSize += typeof chunk === 'string'
        ? Buffer.byteLength(chunk, typeof encoding === 'string' ? encoding : 'utf8')
        : Buffer.isBuffer(chunk) || chunk instanceof Uint8Array
          ? chunk.byteLength
          : Buffer.byteLength(String(chunk));
    }
    // True before `end()` returns, while `writableFinished` is still false.
    this.finished = true;
    super.end(chunk, encoding as never, cb as never);
    return this;
  }

  #scheduleUncork(): void {
    if (this.#uncorkScheduled) return;
    this.#uncorkScheduled = true;
    process.nextTick(() => {
      this.#uncorkScheduled = false;
      this.uncork();
    });
  }

  setHeader(name: string, value: HeaderValue): this {
    if (this.headersSent) {
      throw new ERR_HTTP_HEADERS_SENT('set');
    }
    validateHeaderName(name);
    validateHeaderValue(name, value, this._isLenientHeaderValidation());
    const lower = StringPrototypeToLowerCase(name);
    this._headers[lower] = [name, value];
    const next: [string, string][] = [];
    let inserted = false;
    const values = ArrayIsArray(value) ? value : [value];
    for (let i = 0; i < this.#headerLines.length; i++) {
      if (StringPrototypeToLowerCase(this.#headerLines[i][0]) === lower) {
        if (!inserted) {
          for (let j = 0; j < values.length; j++) {
            ArrayPrototypePush(next, [name, String(values[j])]);
          }
          inserted = true;
        }
      } else {
        ArrayPrototypePush(next, this.#headerLines[i]);
      }
    }
    if (!inserted) {
      for (let j = 0; j < values.length; j++) {
        ArrayPrototypePush(next, [name, String(values[j])]);
      }
    }
    this.#headerLines = next;
    return this;
  }

  #dropHeaderLines(lower: string): void {
    const kept: [string, string][] = [];
    for (let i = 0; i < this.#headerLines.length; i++) {
      if (StringPrototypeToLowerCase(this.#headerLines[i][0]) !== lower) {
        ArrayPrototypePush(kept, this.#headerLines[i]);
      }
    }
    this.#headerLines = kept;
  }

  #putHeader(name: string, value: string): void {
    const lower = StringPrototypeToLowerCase(name);
    this.#dropHeaderLines(lower);
    this._headers[lower] = [name, value];
    ArrayPrototypePush(this.#headerLines, [name, value]);
  }

  appendHeader(name: string, value: HeaderValue): this {
    if (this.headersSent) {
      throw new ERR_HTTP_HEADERS_SENT('append');
    }
    validateHeaderName(name);
    validateHeaderValue(name, value, this._isLenientHeaderValidation());
    const lower = StringPrototypeToLowerCase(name);
    const existing = this._headers[lower];
    const storedName = existing ? existing[0] : name;
    if (existing === undefined) {
      this._headers[lower] = [name, value];
    } else {
      const prev = existing[1];
      const next: string[] = ArrayIsArray(prev) ? ArrayPrototypeSlice(prev) : [String(prev)];
      if (ArrayIsArray(value)) {
        for (let i = 0; i < value.length; i++) {
          ArrayPrototypePush(next, String(value[i]));
        }
      } else {
        ArrayPrototypePush(next, String(value));
      }
      this._headers[lower] = [existing[0], next];
    }
    const added: [string, string][] = [];
    if (ArrayIsArray(value)) {
      for (let i = 0; i < value.length; i++) {
        ArrayPrototypePush(added, [storedName, String(value[i])]);
      }
    } else {
      ArrayPrototypePush(added, [storedName, String(value)]);
    }
    let insertAt = this.#headerLines.length;
    for (let i = this.#headerLines.length - 1; i >= 0; i--) {
      if (StringPrototypeToLowerCase(this.#headerLines[i][0]) === lower) {
        insertAt = i + 1;
        break;
      }
    }
    const next: [string, string][] = [];
    for (let i = 0; i < insertAt; i++) ArrayPrototypePush(next, this.#headerLines[i]);
    for (let i = 0; i < added.length; i++) ArrayPrototypePush(next, added[i]);
    for (let i = insertAt; i < this.#headerLines.length; i++) ArrayPrototypePush(next, this.#headerLines[i]);
    this.#headerLines = next;
    return this;
  }

  getHeader(name: string): HeaderValue | undefined {
    validateString(name, 'name');
    const entry = this._headers[StringPrototypeToLowerCase(name)];
    return entry ? entry[1] : undefined;
  }

  getHeaders(): Record<string, HeaderValue> {
    const out: Record<string, HeaderValue> = ObjectCreate(null);
    const keys = ObjectKeys(this._headers);
    for (let i = 0; i < keys.length; i++) {
      out[keys[i]] = this._headers[keys[i]][1];
    }
    return out;
  }

  getHeaderNames(): string[] {
    return ObjectKeys(this._headers);
  }

  getRawHeaderNames(): string[] {
    const names: string[] = [];
    const keys = ObjectKeys(this._headers);
    for (let i = 0; i < keys.length; i++) {
      ArrayPrototypePush(names, this._headers[keys[i]][0]);
    }
    return names;
  }

  hasHeader(name: string): boolean {
    validateString(name, 'name');
    return this._headers[StringPrototypeToLowerCase(name)] !== undefined;
  }

  removeHeader(name: string): void {
    if (this.headersSent) {
      throw new ERR_HTTP_HEADERS_SENT('remove');
    }
    validateString(name, 'name');
    const key = StringPrototypeToLowerCase(name);
    if (key === 'connection') {
      this._removedConnection = true;
    } else if (key === 'content-length') {
      this._removedContLen = true;
    } else if (key === 'transfer-encoding') {
      this._removedTE = true;
    } else if (key === 'date') {
      this.sendDate = false;
    }
    delete this._headers[key];
    this.#dropHeaderLines(key);
  }

  setHeaders(headers: unknown): this {
    if (this.headersSent) {
      throw new ERR_HTTP_HEADERS_SENT('set');
    }
    if (
      !headers ||
      ArrayIsArray(headers) ||
      typeof (headers as { keys?: unknown }).keys !== 'function' ||
      typeof (headers as { get?: unknown }).get !== 'function'
    ) {
      throw new ERR_INVALID_ARG_TYPE('headers', ['Headers', 'Map'], headers);
    }
    // Headers joins cookies on `get()`, so iterate entries and set cookies once.
    let cookies: string[] | null = null;
    for (const entry of headers as Iterable<readonly [unknown, unknown]>) {
      const key = String(entry[0]);
      const value = entry[1];
      if (key === 'set-cookie') {
        cookies ??= [];
        if (ArrayIsArray(value)) {
          for (let i = 0; i < value.length; i++) {
            ArrayPrototypePush(cookies, String(value[i]));
          }
        } else {
          ArrayPrototypePush(cookies, String(value));
        }
        continue;
      }
      this.setHeader(key, value as HeaderValue);
    }
    if (cookies !== null) {
      this.setHeader('set-cookie', cookies);
    }
    return this;
  }

  addTrailers(headers: Record<string, HeaderValue> | readonly (readonly [string, HeaderValue])[]): void {
    const isArray = ArrayIsArray(headers);
    if (!isArray) {
      validateObject(headers, 'headers');
    }
    const keys = ObjectKeys(headers);
    for (let i = 0; i < keys.length; i++) {
      const key = keys[i];
      let field: string;
      let val: HeaderValue;
      if (isArray) {
        const entry = (headers as readonly (readonly [string, HeaderValue])[])[Number(key)];
        field = entry[0];
        val = entry[1];
      } else {
        field = key;
        val = (headers as Record<string, HeaderValue>)[key];
      }
      validateHeaderName(field, 'Trailer name');
      validateHeaderValue(field, val, this._isLenientHeaderValidation());
      if (ArrayIsArray(val)) {
        for (let j = 0; j < val.length; j++) {
          ArrayPrototypePush(this._trailers, [field, String(val[j])]);
        }
      } else {
        ArrayPrototypePush(this._trailers, [field, String(val)]);
      }
    }
  }

  setTimeout(msecs: number, callback?: () => void): this {
    if (callback) {
      this.on('timeout', callback);
    }
    if (this.socket) setSocketTimeout(this.socket, msecs);
    return this;
  }

  _setUniqueHeaders(headers: unknown): void {
    this.#uniqueHeaders = parseUniqueHeaders(headers);
  }

  _buildHeaderBlock(firstLine: string): string {
    let head = `${firstLine}\r\n`;
    const hasDate = this._headers.date !== undefined;
    const contentLength = this._headers['content-length'];
    const transferEncoding = this._headers['transfer-encoding'];
    const hasConnection = this._headers.connection !== undefined;

    if (contentLength !== undefined) {
      this._contentLength = Number(contentLength[1]);
      this.chunkedEncoding = false;
    } else if (transferEncoding !== undefined) {
      const teVal = StringPrototypeToLowerCase(String(transferEncoding[1]));
      this.chunkedEncoding = teVal.includes('chunked');
    } else if (this.useChunkedEncodingByDefault && this._hasBody) {
      this.chunkedEncoding = true;
    }

    const emittedUnique = new SafeSet<string>();
    for (let i = 0; i < this.#headerLines.length; i++) {
      const name = this.#headerLines[i][0];
      const lower = StringPrototypeToLowerCase(name);
      if (this.#ownLength && lower === 'content-length') continue;
      if (this.#uniqueHeaders?.has(lower)) {
        if (emittedUnique.has(lower)) continue;
        emittedUnique.add(lower);
        const values: string[] = [];
        for (let j = i; j < this.#headerLines.length; j++) {
          if (StringPrototypeToLowerCase(this.#headerLines[j][0]) === lower) {
            ArrayPrototypePush(values, this.#headerLines[j][1]);
          }
        }
        head += `${name}: ${ArrayPrototypeJoin(values, '; ')}\r\n`;
      } else {
        head += `${name}: ${this.#headerLines[i][1]}\r\n`;
      }
    }

    if (this.sendDate && !hasDate) {
      head += `Date: ${DatePrototypeToUTCString(new Date())}\r\n`;
    }
    if (this._removedConnection) {
      this._last = !this.shouldKeepAlive;
    } else if (hasConnection) {
      const connVal = String(this._headers.connection[1]);
      if (RegExpPrototypeExec(RE_CONN_CLOSE, connVal) !== null) {
        this._last = true;
        this.shouldKeepAlive = false;
      } else {
        this.shouldKeepAlive = true;
      }
    } else {
      // HTTP/1.1 can persist without a Content-Length when the body is chunked.
      // A client request can persist because the agent owns the socket.
      const shouldSendKeepAlive = this.shouldKeepAlive &&
        (contentLength !== undefined || this.useChunkedEncodingByDefault || this instanceof ClientRequest);
      if (shouldSendKeepAlive && this.maxRequestsOnConnectionReached) {
        head += 'Connection: close\r\n';
      } else if (shouldSendKeepAlive) {
        head += 'Connection: keep-alive\r\n';
        if (this._headers['keep-alive'] !== undefined) this._defaultKeepAlive = false;
        if (this._keepAliveTimeout && this._defaultKeepAlive) {
          head += `Keep-Alive: timeout=${MathFloor(this._keepAliveTimeout / 1000)}`;
          if (this._maxRequestsPerSocket > 0) head += `, max=${MathFloor(this._maxRequestsPerSocket)}`;
          head += '\r\n';
        }
      } else {
        this._last = true;
        head += 'Connection: close\r\n';
      }
    }
    if (this.#ownLength && contentLength !== undefined) {
      head += `Content-Length: ${contentLength[1]}\r\n`;
    }
    if (contentLength === undefined && transferEncoding === undefined) {
      if (!this._hasBody) {
        this.chunkedEncoding = false;
      } else if (!this.useChunkedEncodingByDefault) {
        // HTTP/1.0 without chunked encoding ends the body by closing, so the
        // connection cannot stay open even when Connection: keep-alive was sent.
        this._last = true;
      } else if (this._removedTE) {
        // Both Content-Length and Transfer-Encoding were removed. The body is
        // delimited by closing the connection, so it must not be chunked.
        this.chunkedEncoding = false;
        this._last = true;
      } else if (this.chunkedEncoding && this._hasBody) {
        head += 'Transfer-Encoding: chunked\r\n';
      }
    }
    head += '\r\n';
    return head;
  }

  _implicitHeader(): void {
    // Overridden by ServerResponse and ClientRequest.
  }

  flushHeaders(): void {
    if (!this.headersSent) {
      this._implicitHeader();
    }
    if (this._header && !this._headerSent && this.socket) {
      this._headerSent = true;
      this.socket.write(this._header);
    }
  }

  _send(data: unknown, encoding?: string | (() => void), callback?: () => void): boolean {
    if (!this.headersSent) {
      this._implicitHeader();
    }
    if (typeof encoding === 'function') {
      callback = encoding;
      encoding = undefined;
    }
    const str = data === '' || data === undefined ? '' : String(data);
    if (str.length === 0) {
      if (this._header && !this._headerSent && this.socket && !this.socket.destroyed) {
        this._headerSent = true;
        return this.socket.write(this._header, callback);
      }
      if (callback) process.nextTick(callback);
      return true;
    }
    return this.write(str, encoding, callback);
  }

  _write(chunk: unknown, encoding: string, callback: (err?: Error | null) => void): void {
    const buf = Buffer.isBuffer(chunk) ? chunk : Buffer.from(String(chunk), encoding);
    this.#sendBody(buf, callback, false);
  }

  _writev = (chunks: Array<{ chunk: unknown; encoding: string }>, callback: (err?: Error | null) => void): void => {
    const parts: Buffer[] = [];
    for (let i = 0; i < chunks.length; i++) {
      const chunk = chunks[i].chunk;
      const buf = Buffer.isBuffer(chunk) ? chunk : Buffer.from(String(chunk), chunks[i].encoding);
      if (buf.length > 0) parts.push(buf);
    }
    const body = parts.length === 0 ? Buffer.alloc(0) : parts.length === 1 ? parts[0] : Buffer.concat(parts);
    this.#sendBody(body, callback, false);
  };

  _final(callback: (err?: Error | null) => void): void {
    if (!this.headersSent) {
      if (
        this._headers['content-length'] === undefined &&
        this._headers['transfer-encoding'] === undefined &&
        this._headers['trailer'] === undefined &&
        this._hasBody &&
        this.useChunkedEncodingByDefault &&
        !this._removedContLen
      ) {
        this.#putHeader('Content-Length', '0');
        this.#ownLength = true;
        this.useChunkedEncodingByDefault = false;
      }
      this._implicitHeader();
    }
    this.#sendBody(Buffer.alloc(0), callback, true);
  }

  #sendBody(body: Buffer, callback: (err?: Error | null) => void, finishing: boolean): void {
    if (!this.headersSent) {
      this._implicitHeader();
    }
    const sock = this.socket;
    if (!sock) {
      // Writes stay queued until a socket is assigned. Completing them here
      // would drop the body and leave `outputSize` behind the high water mark.
      ArrayPrototypePush(this.#pendingOutput, { data: body, callback, finishing });
      return;
    }
    if (sock.destroyed || sock.writableEnded || !sock.writable) {
      callback(null);
      return;
    }
    this._flushPendingOutput();
    const parts: Buffer[] = [];
    if (this._hasBody && body.length > 0 && this.chunkedEncoding) {
      ArrayPrototypePush(this.#chunkedPending, Buffer.from(`${body.length.toString(16)}\r\n`, 'latin1'));
      ArrayPrototypePush(this.#chunkedPending, body);
      ArrayPrototypePush(this.#chunkedPending, Buffer.from('\r\n', 'latin1'));
    }
    // `end()` sets `finished` before it uncorks. Hold the headers and the last
    // chunk until `_final` can send them with the terminating chunk.
    if (this.chunkedEncoding && this._hasBody && this.finished && !finishing) {
      callback(null);
      return;
    }
    if (this._header && !this._headerSent) {
      parts.push(Buffer.from(this._header, 'latin1'));
      this._headerSent = true;
    }
    if (this._hasBody && body.length > 0 && !this.chunkedEncoding) {
      parts.push(body);
    }
    if (this.chunkedEncoding && this._hasBody && this.#chunkedPending.length > 0) {
      for (let i = 0; i < this.#chunkedPending.length; i++) {
        parts.push(this.#chunkedPending[i]);
      }
      this.#chunkedPending = [];
    }
    if (finishing && this.chunkedEncoding && this._hasBody) {
      let tail = '0\r\n';
      const emittedUnique = new SafeSet<string>();
      for (let i = 0; i < this._trailers.length; i++) {
        const name = this._trailers[i][0];
        const lower = StringPrototypeToLowerCase(name);
        if (this.#uniqueHeaders?.has(lower)) {
          if (emittedUnique.has(lower)) continue;
          emittedUnique.add(lower);
          const values: string[] = [];
          for (let j = i; j < this._trailers.length; j++) {
            if (StringPrototypeToLowerCase(this._trailers[j][0]) === lower) {
              ArrayPrototypePush(values, this._trailers[j][1]);
            }
          }
          tail += `${name}: ${ArrayPrototypeJoin(values, '; ')}\r\n`;
        } else {
          tail += `${name}: ${this._trailers[i][1]}\r\n`;
        }
      }
      tail += '\r\n';
      parts.push(Buffer.from(tail, 'latin1'));
    }
    const done = (err?: Error | null): void => {
      // A response has no error of its own when its socket fails: it closes with it.
      if (err && this instanceof ServerResponse) return;
      if (finishing && this instanceof ServerResponse && (this._last || !this.shouldKeepAlive) && sock && !sock.destroyed) {
        sock.end();
      }
      callback(err ?? null);
    };
    if (parts.length === 0) {
      // An OutgoingMessage with no header still ends with an empty socket write.
      // A ServerResponse already sent its header with the body, and Node does
      // not write a second empty chunk in that case.
      if (finishing && !this._headerSent) {
        sock.write(Buffer.alloc(0), done);
        return;
      }
      done(null);
      return;
    }
    sock.write(parts.length === 1 ? parts[0] : Buffer.concat(parts), done);
  }

  _flushPendingOutput(): void {
    if (!this.socket || this.#pendingOutput.length === 0) return;
    const pending = this.#pendingOutput;
    this.#pendingOutput = [];
    this.outputSize = 0;
    for (let i = 0; i < pending.length; i++) {
      const item = pending[i];
      this.#sendBody(item.data, item.callback, item.finishing);
    }
  }

  _destroy(err: Error | null, callback: (err?: Error | null) => void): void {
    const pending = this.#pendingOutput;
    this.#pendingOutput = [];
    this.outputSize = 0;
    for (let i = 0; i < pending.length; i++) {
      pending[i].callback(err);
    }
    if (this.socket && !this.socket.destroyed) {
      this.socket.destroy(err ?? undefined);
    }
    callback(err);
  }
}

class ServerResponse extends OutgoingMessage {
  statusCode = 200;
  statusMessage: string | undefined = undefined;
  req: IncomingMessage;
  _sent100 = false;

  constructor(req: IncomingMessage, options?: { rejectNonStandardBodyWrites?: boolean }) {
    super();
    this.req = req;
    this.sendDate = true;
    const server = req?.socket?.server as { rejectNonStandardBodyWrites?: boolean } | null | undefined;
    this.rejectNonStandardBodyWrites = options?.rejectNonStandardBodyWrites
      ?? server?.rejectNonStandardBodyWrites
      ?? false;
    const socketHwm = req?.socket?.writableHighWaterMark;
    if (typeof socketHwm === 'number') {
      this[kHighWaterMark] = socketHwm;
      this._writableState.highWaterMark = socketHwm;
    }
    const unique = (req?.socket?.server as { uniqueHeaders?: Set<string> | null } | null | undefined)?.uniqueHeaders;
    if (unique) {
      this._setUniqueHeaders([...unique]);
    }
    if (req?.method === 'HEAD') {
      this._hasBody = false;
    }
    const conn = StringPrototypeToLowerCase(String(req?.headers?.connection ?? ''));
    if (req?.httpVersionMajor === 1 && req?.httpVersionMinor === 0) {
      this.shouldKeepAlive = conn === 'keep-alive';
      // An HTTP/1.0 client that sent TE: chunked can receive a chunked body,
      // which lets the connection stay open without Content-Length.
      this.useChunkedEncodingByDefault = RegExpPrototypeExec(RE_TE_CHUNKED, String(req?.headers?.te ?? '')) !== null;
    } else {
      this.shouldKeepAlive = conn !== 'close';
    }
  }

  assignSocket(socket: SocketInstance): void {
    if (socket._httpMessage) {
      throw new ERR_HTTP_SOCKET_ASSIGNED();
    }
    socket._httpMessage = this;
    this.socket = socket;
    this.connection = socket;
    this.emit('socket', socket);
    this._flushPendingOutput();
  }

  detachSocket(socket: SocketInstance): void {
    if (socket._httpMessage === this) {
      socket._httpMessage = null;
    }
    if (this.socket === socket) {
      this.socket = null;
      this.connection = null;
    }
  }

  writeContinue(cb?: () => void): void {
    this.writeInformation(100, null, cb);
    this._sent100 = true;
  }

  writeProcessing(cb?: () => void): void {
    this.writeInformation(102, null, cb);
  }

  writeEarlyHints(hints: Record<string, HeaderValue>, cb?: () => void): void {
    validateObject(hints, 'hints');
    if (hints.link === null || hints.link === undefined) {
      return;
    }
    const link = validateLinkHeaderValue(hints.link);
    if (link.length === 0) {
      return;
    }
    if (checkInvalidHeaderChar(link)) {
      throw new ERR_INVALID_CHAR('header content', 'Link');
    }
    const headers: Record<string, HeaderValue> = ObjectCreate(null);
    headers.Link = link;
    const keys = ObjectKeys(hints);
    for (let i = 0; i < keys.length; i++) {
      const key = keys[i];
      if (key !== 'link') {
        headers[key] = hints[key];
      }
    }
    this.writeInformation(103, headers, cb);
  }

  writeInformation(
    statusCode: number,
    headers?: Record<string, HeaderValue> | readonly string[] | readonly (readonly [string, HeaderValue])[] | null | (() => void),
    cb?: () => void,
  ): void {
    if (this.headersSent) {
      throw new ERR_HTTP_HEADERS_SENT('write');
    }
    if (typeof headers === 'function') {
      cb = headers;
      headers = undefined;
    }
    validateInteger(statusCode, 'statusCode', 100, 199);
    if (statusCode === 101) {
      throw new ERR_HTTP_INVALID_STATUS_CODE(statusCode);
    }
    const statusMessage = STATUS_CODES[statusCode] || 'unknown';
    let head = `HTTP/1.1 ${statusCode} ${statusMessage}\r\n`;
    const lenient = this._isLenientHeaderValidation();
    if (headers !== undefined && headers !== null) {
      if (ArrayIsArray(headers)) {
        if (headers.length > 0 && ArrayIsArray(headers[0])) {
          const pairs = headers as readonly (readonly [string, HeaderValue])[];
          for (let i = 0; i < pairs.length; i++) {
            head += informationHeader(pairs[i][0], pairs[i][1], lenient);
          }
        } else {
          const flat = headers as readonly string[];
          if (flat.length % 2 !== 0) {
            throw new ERR_INVALID_ARG_VALUE('headers', headers);
          }
          for (let i = 0; i < flat.length; i += 2) {
            head += informationHeader(flat[i], flat[i + 1], lenient);
          }
        }
      } else {
        validateObject(headers, 'headers');
        const record = headers as Record<string, HeaderValue>;
        const keys = ObjectKeys(record);
        for (let i = 0; i < keys.length; i++) {
          const key = keys[i];
          head += informationHeader(key, record[key], lenient);
        }
      }
    }
    head += '\r\n';
    this.socket?.write(head, cb);
  }

  writeHead(
    statusCode: number,
    reason?: string | Record<string, HeaderValue> | readonly string[] | readonly (readonly [string, HeaderValue])[],
    obj?: Record<string, HeaderValue> | readonly string[] | readonly (readonly [string, HeaderValue])[],
  ): this {
    if (this.headersSent) {
      throw new ERR_HTTP_HEADERS_SENT('write');
    }
    const code = Number(statusCode);
    if (NumberIsNaN(code) || code < 100 || code > 999 || (code | 0) !== code) {
      throw new ERR_HTTP_INVALID_STATUS_CODE(statusCode);
    }

    let statusMessage: string;
    let headersArg: Record<string, HeaderValue> | readonly string[] | readonly (readonly [string, HeaderValue])[] | undefined;

    if (typeof reason === 'string') {
      statusMessage = reason;
      headersArg = obj;
    } else {
      statusMessage = this.statusMessage || STATUS_CODES[code] || 'unknown';
      // writeHead(statusCode, undefined, headers) still takes the third argument.
      headersArg = obj ?? reason;
    }

    if (checkInvalidHeaderChar(statusMessage)) {
      throw new ERR_INVALID_CHAR('statusMessage', statusMessage);
    }

    this.statusCode = code;
    this.statusMessage = statusMessage;

    if (headersArg !== undefined) {
      if (ArrayIsArray(headersArg)) {
        if (headersArg.length > 0 && ArrayIsArray(headersArg[0])) {
          const pairs = headersArg as readonly (readonly [string, HeaderValue])[];
          for (let i = 0; i < pairs.length; i++) {
            this.appendHeader(pairs[i][0], pairs[i][1]);
          }
        } else {
          const flat = headersArg as readonly string[];
          if (flat.length % 2 !== 0) {
            throw new ERR_INVALID_ARG_VALUE('headers', headersArg);
          }
          // writeHead headers replace earlier values of the same name, while
          // a repeated name inside the array stays as separate fields.
          for (let i = 0; i + 1 < flat.length; i += 2) {
            this.removeHeader(String(flat[i]));
          }
          for (let i = 0; i + 1 < flat.length; i += 2) {
            if (flat[i]) this.appendHeader(String(flat[i]), flat[i + 1]);
          }
        }
      } else if (typeof headersArg === 'object' && headersArg !== null) {
        const record = headersArg as Record<string, HeaderValue>;
        const keys = ObjectKeys(record);
        for (let i = 0; i < keys.length; i++) {
          const k = keys[i];
          this.setHeader(k, record[k]);
        }
      }
    }

    if (code === 204 || code === 304 || (code >= 100 && code <= 199)) {
      this._hasBody = false;
      this.useChunkedEncodingByDefault = false;
      this.chunkedEncoding = false;
      if ((code === 204 || code === 304) && this._headers['transfer-encoding'] !== undefined) {
        this.shouldKeepAlive = false;
      }
    }

    this._header = this._buildHeaderBlock(`HTTP/1.1 ${code} ${statusMessage}`);
    this.headersSent = true;
    return this;
  }

  _implicitHeader(): void {
    if (!this.headersSent) {
      this.writeHead(this.statusCode, this.statusMessage);
    }
  }
}

// ---------------------------------------------------------------------------
// Incremental HTTP/1.1 parser (shared by Server and ClientRequest)
// ---------------------------------------------------------------------------

interface ParsedHead {
  firstLine: string;
  headers: [string, string][];
}

function findCRLF(buf: Uint8Array): number {
  for (let i = 0; i + 1 < buf.length; i++) {
    if (buf[i] === 0x0d && buf[i + 1] === 0x0a) {
      return i;
    }
  }
  return -1;
}

function findHeaderEnd(buf: Buffer): number {
  for (let i = 0; i + 3 < buf.length; i++) {
    if (buf[i] === 0x0d && buf[i + 1] === 0x0a && buf[i + 2] === 0x0d && buf[i + 3] === 0x0a) {
      return i;
    }
  }
  return -1;
}

function parseHeadBlock(raw: string): ParsedHead | null {
  const lines = StringPrototypeSplit(raw, '\r\n');
  if (lines.length === 0) return null;
  const firstLine = lines[0];
  const headers: [string, string][] = [];
  for (let i = 1; i < lines.length; i++) {
    const line = lines[i];
    if (line.length === 0) continue;
    const colon = ArrayPrototypeIndexOf(StringPrototypeSplit(line, ''), ':');
    if (colon <= 0) return null;
    const name = StringPrototypeSlice(line, 0, colon);
    const value = StringPrototypeTrim(StringPrototypeSlice(line, colon + 1));
    ArrayPrototypePush(headers, [name, value]);
  }
  return { firstLine, headers };
}

type HeaderValidation = 'strict' | 'relaxed' | 'insecure';

function requestOptionsFromURL(input: URL): RequestOptions {
  const base: RequestOptions = {
    protocol: input.protocol,
    hostname: input.hostname.startsWith('[') ? input.hostname.slice(1, -1) : input.hostname,
    port: input.port ? Number(input.port) : undefined,
    path: `${input.pathname}${input.search}`,
  };
  const extra = input as URL & { headers?: RequestOptions['headers'] };
  if (extra.headers !== undefined) {
    base.headers = extra.headers;
  }
  if (input.username || input.password) {
    base.auth = `${decodeURIComponent(input.username)}:${decodeURIComponent(input.password)}`;
  }
  return base;
}

function parseUniqueHeaders(headers: unknown): Set<string> | null {
  if (!ArrayIsArray(headers)) return null;
  const unique = new SafeSet<string>();
  for (let i = 0; i < headers.length; i++) {
    unique.add(StringPrototypeToLowerCase(String(headers[i])));
  }
  return unique;
}

function headerValidationMode(
  httpValidation: string | undefined,
  insecureHTTPParser: boolean | undefined,
): HeaderValidation {
  if (httpValidation === 'relaxed' || httpValidation === 'insecure' || httpValidation === 'strict') {
    return httpValidation;
  }
  return insecureHTTPParser ? 'insecure' : 'strict';
}

class HttpParser {
  static REQUEST = 0;
  static RESPONSE = 1;
  static kLenientNone = 0;
  static kLenientHeaderValueRelaxed = 1 << 10;
  static kLenientAll = 0xffff;
  #mode: 'request' | 'response';
  #validation: HeaderValidation;
  #buf: Buffer = Buffer.alloc(0);
  #state: 'head' | 'body_cl' | 'body_chunk_size' | 'body_chunk_data' | 'body_chunk_crlf' | 'body_eof' = 'head';
  #remaining = 0;
  #currentMsg: IncomingMessage | null = null;
  #socket: SocketInstance;
  #onHeadersComplete: (msg: IncomingMessage, head: Buffer) => void | boolean;
  #onMessageComplete: (msg: IncomingMessage) => void;
  #onError: (err: Error) => void;
  #expectNoBody: () => boolean;
  #rawPacket: Buffer = Buffer.alloc(0);
  #IncomingMessage: new (socket?: SocketInstance) => IncomingMessage;
  #maxHeadersCount: () => number | null;
  #joinDuplicateHeaders = false;
  #onMessageBegin: () => void;
  #messageStarted = false;

  constructor(
    mode: 'request' | 'response' | number,
    socket: SocketInstance,
    onHeadersComplete: (msg: IncomingMessage, head: Buffer) => void | boolean,
    onMessageComplete: (msg: IncomingMessage) => void,
    onError: (err: Error) => void,
    expectNoBody: () => boolean = () => false,
    IncomingMessageClass: new (socket?: SocketInstance) => IncomingMessage = IncomingMessage,
    validation: HeaderValidation = 'strict',
    maxHeadersCount: () => number | null = () => null,
    joinDuplicateHeaders = false,
    onMessageBegin: () => void = () => {},
  ) {
    this.#mode = mode === 1 || mode === 'response' ? 'response' : 'request';
    this.#socket = socket;
    this.#onHeadersComplete = onHeadersComplete;
    this.#onMessageComplete = onMessageComplete;
    this.#onError = onError;
    this.#expectNoBody = expectNoBody;
    this.#IncomingMessage = IncomingMessageClass;
    this.#validation = validation;
    this.#maxHeadersCount = maxHeadersCount;
    this.#joinDuplicateHeaders = joinDuplicateHeaders === true;
    this.#onMessageBegin = onMessageBegin;
  }

  feed(chunk: Buffer): void {
    this.#rawPacket = chunk;
    this.#buf = this.#buf.length === 0 ? chunk : Buffer.concat([this.#buf, chunk]);

    while (true) {
      // Empty lines before a message are not part of it, and start no clock.
      if (this.#state === 'head' && !this.#messageStarted) {
        let start = 0;
        while (start < this.#buf.length && (this.#buf[start] === 0x0d || this.#buf[start] === 0x0a)) start++;
        if (start > 0) this.#buf = this.#buf.subarray(start);
        if (this.#buf.length === 0) return;
      }
      // The first byte of a request starts the headers/request timeout clock.
      // A pipelined request in the same chunk starts a new clock here.
      if (this.#mode === 'request' && !this.#messageStarted && this.#state === 'head' && this.#buf.length > 0) {
        this.#messageStarted = true;
        this.#onMessageBegin();
      }
      if (this.#state === 'head') {
        const endIdx = findHeaderEnd(this.#buf);
        // Body bytes can share the chunk with the headers. A newline in the
        // body is not a header line ending.
        if (!this.#checkPartialHead(endIdx < 0 ? this.#buf.length : endIdx + 4)) return;
        if (endIdx < 0) {
          if (this.#buf.length > maxHeaderSize) {
            this.#fail(createParseError('HPE_HEADER_OVERFLOW', 'Header overflow', this.#buf.length));
          }
          return;
        }
        const headRaw = this.#buf.subarray(0, endIdx).toString('latin1');
        this.#buf = this.#buf.subarray(endIdx + 4);
        const parsed = parseHeadBlock(headRaw);
        if (!parsed) {
          this.#fail(createParseError('HPE_INVALID_HEADER_TOKEN', 'Invalid header token', 0));
          return;
        }
        const msg = new this.#IncomingMessage(this.#socket);
        msg.joinDuplicateHeaders = this.#joinDuplicateHeaders;
        if (this.#mode === 'request') {
          const parts = StringPrototypeSplit(parsed.firstLine, ' ');
          if (parts.length < 3 || !methodKnown(parts[0])) {
            this.#fail(createParseError('HPE_INVALID_METHOD', 'Invalid method encountered', 0));
            return;
          }
          if (!parts[2].startsWith('HTTP/')) {
            this.#fail(createParseError('HPE_INVALID_CONSTANT', 'Expected HTTP/, RTSP/ or ICE/', 0));
            return;
          }
          msg.method = parts[0];
          msg.url = parts[1];
          const ver = StringPrototypeSlice(parts[2], 5);
          const [maj, min] = StringPrototypeSplit(ver, '.');
          msg.httpVersion = ver;
          msg.httpVersionMajor = NumberParseInt(maj, 10) || 1;
          msg.httpVersionMinor = NumberParseInt(min, 10) || 0;
        } else {
          const firstSpace = parsed.firstLine.indexOf(' ');
          if (firstSpace < 0 || responsePrefixState(parsed.firstLine) !== 'ok') {
            this.#fail(createParseError('HPE_INVALID_CONSTANT', 'Expected HTTP/, RTSP/ or ICE/', 0));
            return;
          }
          const ver = StringPrototypeSlice(parsed.firstLine, 5, firstSpace);
          const [maj, min] = StringPrototypeSplit(ver, '.');
          msg.httpVersion = ver;
          msg.httpVersionMajor = NumberParseInt(maj, 10) || 1;
          msg.httpVersionMinor = NumberParseInt(min, 10) || 0;
          const rest = StringPrototypeSlice(parsed.firstLine, firstSpace + 1);
          const secondSpace = rest.indexOf(' ');
          const codeStr = secondSpace >= 0 ? StringPrototypeSlice(rest, 0, secondSpace) : rest;
          msg.statusCode = NumberParseInt(codeStr, 10);
          msg.statusMessage = secondSpace >= 0 ? StringPrototypeSlice(rest, secondSpace + 1) : '';
        }

        const headerError = this.#headerError(parsed.headers, headRaw);
        if (headerError) {
          this.#fail(headerError);
          return;
        }

        const maxHeadersCount = this.#maxHeadersCount();
        const maxHeaderPairs = typeof maxHeadersCount === 'number' ? maxHeadersCount << 1 : MAX_HEADER_PAIRS;
        // Request parsers reject a header block past the limit. Response parsers
        // keep the first `maxHeadersCount` fields and drop the rest.
        if (this.#mode === 'request' && maxHeaderPairs > 0 && parsed.headers.length * 2 > maxHeaderPairs) {
          this.#fail(createParseError('HPE_HEADER_OVERFLOW', 'Header overflow', 0));
          return;
        }
        const headerLimit = maxHeaderPairs > 0 ? maxHeaderPairs >> 1 : parsed.headers.length;
        const headerCount = parsed.headers.length < headerLimit ? parsed.headers.length : headerLimit;
        for (let i = 0; i < headerCount; i++) {
          msg._addHeaderLine(parsed.headers[i][0], parsed.headers[i][1]);
        }

        this.#currentMsg = msg;
        // A protocol upgrade hands the unparsed tail and socket to the listener.
        if (this.#onHeadersComplete(msg, this.#buf) === true) {
          this.#currentMsg = null;
          this.#buf = Buffer.alloc(0);
          this.#messageStarted = false;
          this.#onMessageComplete(msg);
          return;
        }

        const te = StringPrototypeToLowerCase(String(msg.headers['transfer-encoding'] ?? ''));
        const clHeader = msg.headers['content-length'];
        const noBody = this.#mode === 'response' && (
          this.#expectNoBody() ||
          msg.statusCode === 204 ||
          msg.statusCode === 304 ||
          (msg.statusCode !== null && msg.statusCode >= 100 && msg.statusCode < 200)
        );

        if (noBody) {
          this.#finishMessage();
          continue;
        } else if (te.includes('chunked')) {
          this.#state = 'body_chunk_size';
          continue;
        } else if (clHeader !== undefined) {
          const len = NumberParseInt(String(clHeader), 10);
          if (NumberIsNaN(len) || len < 0) {
            this.#fail(createParseError('HPE_INVALID_CONTENT_LENGTH', 'Invalid Content-Length', 0));
            return;
          }
          this.#remaining = len;
          if (len === 0) {
            this.#finishMessage();
            continue;
          }
          this.#state = 'body_cl';
          continue;
        } else if (this.#mode === 'request') {
          this.#finishMessage();
          continue;
        } else {
          this.#state = 'body_eof';
          if (this.#buf.length > 0) {
            const data = this.#buf;
            this.#buf = Buffer.alloc(0);
            this.#currentMsg._pushBody(data);
          }
          return;
        }
      }

      if (this.#state === 'body_cl') {
        if (this.#buf.length === 0) return;
        const take = this.#buf.length < this.#remaining ? this.#buf.length : this.#remaining;
        const slice = this.#buf.subarray(0, take);
        this.#buf = this.#buf.subarray(take);
        this.#remaining -= take;
        this.#currentMsg?._pushBody(slice);
        if (this.#remaining === 0) {
          this.#finishMessage();
          continue;
        }
        return;
      }

      if (this.#state === 'body_chunk_size') {
        // Chunk data after the size line may contain a bare LF. Only the size
        // line itself has to end with CRLF.
        const sizeCrlf = findCRLF(this.#buf);
        const sizeLimit = sizeCrlf < 0 ? this.#buf.length : sizeCrlf + 2;
        if (!this.#checkLineEndings(false, sizeLimit)) return;
        const crlfIdx = sizeCrlf;
        if (crlfIdx < 0) return;
        const sizeLine = this.#buf.subarray(0, crlfIdx).toString('latin1');
        this.#buf = this.#buf.subarray(crlfIdx + 2);
        const semi = sizeLine.indexOf(';');
        const hex = StringPrototypeTrim(semi >= 0 ? StringPrototypeSlice(sizeLine, 0, semi) : sizeLine);
        let hexOk = hex.length > 0;
        for (let h = 0; h < hex.length; h++) {
          const code = hex.charCodeAt(h);
          const digit = code >= 0x30 && code <= 0x39;
          const lower = code >= 0x61 && code <= 0x66;
          const upper = code >= 0x41 && code <= 0x46;
          if (!digit && !lower && !upper) hexOk = false;
        }
        if (!hexOk) {
          this.#fail(createParseError('HPE_INVALID_CHUNK_SIZE', 'Invalid character in chunk size header', 0));
          return;
        }
        const size = NumberParseInt(hex, 16);
        if (NumberIsNaN(size) || size < 0) {
          this.#fail(createParseError('HPE_INVALID_CHUNK_SIZE', 'Invalid character in chunk size header', 0));
          return;
        }
        if (size === 0) {
          // The last chunk is `0\r\n` plus either a bare CRLF or trailers
          // ending in CRLFCRLF. Wait until that terminator has arrived.
          if (this.#buf.length < 2) return;
          if (this.#buf[0] === 0x0d && this.#buf[1] === 0x0a) {
            this.#buf = this.#buf.subarray(2);
          } else {
            const dbl = findHeaderEnd(this.#buf);
            if (dbl < 0) return;
            const trailerRaw = this.#buf.subarray(0, dbl).toString('latin1');
            this.#buf = this.#buf.subarray(dbl + 4);
            const trailerLines = StringPrototypeSplit(trailerRaw, '\r\n');
            for (let i = 0; i < trailerLines.length; i++) {
              const colon = trailerLines[i].indexOf(':');
              if (colon > 0 && this.#currentMsg) {
                const k = StringPrototypeSlice(trailerLines[i], 0, colon);
                const v = StringPrototypeTrim(StringPrototypeSlice(trailerLines[i], colon + 1));
                ArrayPrototypePush(this.#currentMsg.rawTrailers, k, v);
                const trailerKey = StringPrototypeToLowerCase(k);
                const prevTrailer = this.#currentMsg.trailers[trailerKey];
                this.#currentMsg.trailers[trailerKey] = prevTrailer === undefined ? v : `${prevTrailer}, ${v}`;
                const distinct = this.#currentMsg.trailersDistinct[trailerKey];
                if (distinct === undefined) {
                  this.#currentMsg.trailersDistinct[trailerKey] = [v];
                } else {
                  ArrayPrototypePush(distinct, v);
                }
              }
            }
          }
          this.#finishMessage();
          continue;
        }
        this.#remaining = size;
        this.#state = 'body_chunk_data';
        continue;
      }

      if (this.#state === 'body_chunk_data') {
        if (this.#buf.length === 0) return;
        const take = this.#buf.length < this.#remaining ? this.#buf.length : this.#remaining;
        const slice = this.#buf.subarray(0, take);
        this.#buf = this.#buf.subarray(take);
        this.#remaining -= take;
        this.#currentMsg?._pushBody(slice);
        if (this.#remaining === 0) {
          this.#state = 'body_chunk_crlf';
          continue;
        }
        return;
      }

      if (this.#state === 'body_chunk_crlf') {
        if (this.#buf.length < 2) return;
        this.#buf = this.#buf.subarray(2);
        this.#state = 'body_chunk_size';
        continue;
      }

      if (this.#state === 'body_eof') {
        if (this.#buf.length > 0) {
          const data = this.#buf;
          this.#buf = Buffer.alloc(0);
          this.#currentMsg?._pushBody(data);
        }
        return;
      }
    }
  }

  eof(): boolean {
    this.#rawPacket = this.#buf;
    if (this.#state === 'body_eof' && this.#currentMsg) {
      this.#finishMessage();
      return true;
    }
    if (this.#currentMsg && !this.#currentMsg.complete) {
      const msg = this.#currentMsg;
      this.#currentMsg = null;
      if (!msg.aborted) {
        msg.aborted = true;
        msg.emit('aborted');
        if (msg.listenerCount('error') > 0) {
          msg.destroy(createAbortedError());
        } else {
          msg.destroy();
        }
      }
      return true;
    }
    if (this.#state !== 'head' || this.#buf.length > 0) {
      this.#fail(createParseError('HPE_INVALID_EOF_STATE', 'Invalid EOF state', 0, true));
      return false;
    }
    return true;
  }

  #fail(err: ParseError): void {
    err.rawPacket = this.#rawPacket;
    this.#buf = Buffer.alloc(0);
    this.#onError(err);
  }

  #checkLineEndings(requestLine: boolean, limit = this.#buf.length): boolean {
    const end = limit < this.#buf.length ? limit : this.#buf.length;
    for (let i = 0; i < end; i++) {
      const c = this.#buf[i];
      if (c === 0x0a && (i === 0 || this.#buf[i - 1] !== 0x0d)) {
        if (requestLine && this.#mode === 'request') {
          this.#fail(createParseError('HPE_INVALID_VERSION', 'Expected CRLF after version', i));
        } else {
          this.#fail(createParseError('HPE_LF_EXPECTED', 'LF expected', i));
        }
        return false;
      }
      if (c === 0x0d) {
        if (i + 1 >= end) return true;
        if (this.#buf[i + 1] !== 0x0a) {
          this.#fail(createParseError('HPE_LF_EXPECTED', 'LF expected', i + 1));
          return false;
        }
      }
    }
    return true;
  }

  #checkPartialHead(limit: number): boolean {
    const firstCrlf = findCRLF(this.#buf);
    const requestLine = firstCrlf < 0 || firstCrlf >= limit;
    if (!this.#checkLineEndings(requestLine, limit)) return false;
    if (this.#buf.length === 0) return true;
    if (this.#mode === 'response') {
      const text = this.#buf.subarray(0, limit).toString('latin1');
      const state = responsePrefixState(text.length > 5 ? StringPrototypeSlice(text, 0, 5) : text);
      if (state === 'bad') {
        this.#fail(createParseError('HPE_INVALID_CONSTANT', 'Expected HTTP/, RTSP/ or ICE/', 0));
        return false;
      }
      return true;
    }
    let i = 0;
    while (i < this.#buf.length && this.#buf[i] !== 0x20) {
      const prefix = this.#buf.subarray(0, i + 1).toString('latin1');
      if (!methodPrefixAllowed(prefix)) {
        const methodSoFar = this.#buf.subarray(0, i).toString('latin1');
        if (i > 0 && methodKnown(methodSoFar)) {
          this.#fail(createParseError('HPE_INVALID_METHOD', 'Expected space after method', i));
        } else {
          this.#fail(createParseError('HPE_INVALID_METHOD', 'Invalid method encountered', i));
        }
        return false;
      }
      i++;
    }
    if (i < this.#buf.length && this.#buf[i] === 0x20) {
      const method = this.#buf.subarray(0, i).toString('latin1');
      if (!methodKnown(method)) {
        this.#fail(createParseError('HPE_INVALID_METHOD', 'Invalid method encountered', i));
        return false;
      }
    }
    return true;
  }

  #headerError(headers: [string, string][], headRaw: string): ParseError | null {
    let contentLength: string | null = null;
    let sawContentLength = false;
    let transferEncoding: string | null = null;
    let transferEncodingCount = 0;
    const lenientValues = this.#validation !== 'strict';
    for (let i = 0; i < headers.length; i++) {
      const key = StringPrototypeToLowerCase(headers[i][0]);
      const value = headers[i][1];
      if (!checkIsHttpToken(headers[i][0]) || checkInvalidHeaderChar(value, lenientValues)) {
        return createParseError('HPE_INVALID_HEADER_TOKEN', 'Invalid header token', 0);
      }
      if (key === 'content-length') {
        if (sawContentLength && contentLength !== value) {
          return createParseError('HPE_UNEXPECTED_CONTENT_LENGTH', 'Duplicate Content-Length', 0);
        }
        sawContentLength = true;
        contentLength = value;
      } else if (key === 'transfer-encoding') {
        transferEncodingCount++;
        const next = StringPrototypeToLowerCase(value);
        transferEncoding = transferEncoding === null ? next : `${transferEncoding}, ${next}`;
      }
    }
    if (transferEncodingCount > 1 && this.#validation !== 'insecure') {
      return createParseError('HPE_INVALID_TRANSFER_ENCODING', 'Invalid `Transfer-Encoding` header value', 0);
    }
    if (transferEncoding !== null && sawContentLength) {
      const at = headRaw.toLowerCase().indexOf('transfer-encoding');
      return createParseError(
        'HPE_INVALID_TRANSFER_ENCODING',
        "Transfer-Encoding can't be present with Content-Length",
        at < 0 ? 0 : at,
      );
    }
    if (transferEncoding !== null) {
      const parts = StringPrototypeSplit(transferEncoding, ',');
      const last = StringPrototypeTrim(parts[parts.length - 1]);
      if (last !== 'chunked' && transferEncoding !== 'identity' && transferEncoding !== 'gzip' && transferEncoding !== 'deflate') {
        // A lone coding other than chunked is accepted; chunked must be last.
        if (parts.length > 1) {
          return createParseError('HPE_INVALID_TRANSFER_ENCODING', 'Invalid `Transfer-Encoding` header value', 0);
        }
      }
      if (last === 'chunked') {
        for (let i = 0; i < parts.length - 1; i++) {
          if (StringPrototypeTrim(parts[i]) === 'chunked' && this.#validation !== 'insecure') {
            return createParseError('HPE_INVALID_TRANSFER_ENCODING', 'Invalid `Transfer-Encoding` header value', 0);
          }
        }
      } else if (parts.length > 1) {
        return createParseError('HPE_INVALID_TRANSFER_ENCODING', 'Invalid `Transfer-Encoding` header value', 0);
      }
    }
    return null;
  }

  #finishMessage(): void {
    const msg = this.#currentMsg;
    this.#currentMsg = null;
    this.#state = 'head';
    this.#remaining = 0;
    this.#messageStarted = false;
    if (msg) {
      msg.complete = true;
      msg._startSocket();
      msg.push(null);
      this.#onMessageComplete(msg);
    }
  }
}

// ---------------------------------------------------------------------------
// Agent
// ---------------------------------------------------------------------------

export interface AgentOptions {
  keepAlive?: boolean;
  keepAliveMsecs?: number;
  maxSockets?: number;
  maxTotalSockets?: number;
  maxFreeSockets?: number;
  timeout?: number;
  scheduling?: 'lifo' | 'fifo';
  agentKeepAliveTimeoutBuffer?: number;
}

interface QueuedRequest {
  req: ClientRequest;
  options: Record<string, unknown>;
}

function copyRecord(source: object): Record<string, unknown> {
  const out: Record<string, unknown> = ObjectCreate(null);
  const keys = ObjectKeys(source);
  for (let i = 0; i < keys.length; i++) {
    const key = keys[i];
    out[key] = source[key as keyof typeof source];
  }
  return out;
}

function createAbortedError(): Error & { code?: string } {
  const err = new Error('aborted') as Error & { code?: string };
  err.code = 'ECONNRESET';
  return err;
}

function createHangUpError(): Error & { code?: string } {
  const err = new Error('socket hang up') as Error & { code?: string };
  err.code = 'ECONNRESET';
  return err;
}

function validateHost(host: unknown, name: string): string | null | undefined {
  if (host !== null && host !== undefined && typeof host !== 'string') {
    throw new ERR_INVALID_ARG_TYPE(`options.${name}`, ['string', 'undefined', 'null'], host);
  }
  return host as string | null | undefined;
}

function setSocketTimeout(socket: SocketInstance, msecs: number, callback?: () => void): void {
  if (typeof socket.setTimeout === 'function') {
    socket.setTimeout(msecs, callback);
  }
}

function freeSocketErrorListener(this: SocketInstance, err: Error): void {
  this.destroy(err);
}

class Agent extends EventEmitter {
  defaultPort = 80;
  protocol = 'http:';
  keepAlive: boolean;
  keepAliveMsecs: number;
  maxSockets: number;
  maxTotalSockets: number;
  maxFreeSockets: number;
  scheduling: 'lifo' | 'fifo';
  agentKeepAliveTimeoutBuffer: number;
  totalSocketCount = 0;
  options: AgentOptions;
  sockets: Record<string, SocketInstance[]> = ObjectCreate(null);
  freeSockets: Record<string, SocketInstance[]> = ObjectCreate(null);
  requests: Record<string, QueuedRequest[]> = ObjectCreate(null);
  #trackedSockets: Set<SocketInstance> = new SafeSet();

  constructor(options?: AgentOptions) {
    super();
    const opts = options ?? {};
    this.options = opts;
    this.keepAlive = Boolean(opts.keepAlive);
    this.keepAliveMsecs = opts.keepAliveMsecs ?? 1000;
    this.maxSockets = opts.maxSockets ?? Infinity;
    this.maxTotalSockets = opts.maxTotalSockets ?? Infinity;
    this.maxFreeSockets = opts.maxFreeSockets ?? 256;
    if (opts.maxTotalSockets !== undefined) {
      validateNumber(opts.maxTotalSockets, 'maxTotalSockets', 1);
    }
    if (opts.maxSockets !== undefined) {
      validateNumber(opts.maxSockets, 'maxSockets', 1);
    }
    if (opts.maxFreeSockets !== undefined) {
      validateNumber(opts.maxFreeSockets, 'maxFreeSockets', 1);
    }
    this.scheduling = opts.scheduling ?? 'lifo';
    this.agentKeepAliveTimeoutBuffer =
      typeof opts.agentKeepAliveTimeoutBuffer === 'number' &&
      opts.agentKeepAliveTimeoutBuffer >= 0 &&
      NumberIsFinite(opts.agentKeepAliveTimeoutBuffer)
        ? opts.agentKeepAliveTimeoutBuffer
        : 1000;
  }

  getName(options: Record<string, unknown> = {}): string {
    let name = (options.host as string | undefined) || 'localhost';
    name += ':';
    if (options.port) {
      name += options.port;
    }
    name += ':';
    if (options.localAddress) {
      name += options.localAddress;
    }
    if (options.family === 4 || options.family === 6) {
      name += `:${options.family}`;
    }
    if (options.socketPath) {
      name += `:${options.socketPath}`;
    }
    return name;
  }

  #removeFromList(map: Record<string, SocketInstance[]>, name: string, socket: SocketInstance): boolean {
    const list = map[name];
    if (!list) return false;
    const idx = ArrayPrototypeIndexOf(list, socket);
    if (idx < 0) return false;
    list.splice(idx, 1);
    if (list.length === 0) {
      delete map[name];
    }
    return true;
  }

  #pumpQueue(name: string): void {
    const q = this.requests[name];
    if (!q || q.length === 0) return;
    while (q.length > 0) {
      const active = this.sockets[name]?.length ?? 0;
      if (active >= this.maxSockets || this.totalSocketCount >= this.maxTotalSockets) {
        break;
      }
      const next = q.shift()!;
      if (q.length === 0) {
        delete this.requests[name];
      }
      if (next.req.destroyed) continue;
      this.createSocket(next.req, next.options, (err, socket) => {
        if (err || !socket) {
          next.req.destroy(err ?? new Error('socket creation failed'));
          return;
        }
        next.req._attachSocket(socket, this, name, next.options);
      });
    }
  }

  _createRawSocket(options: Record<string, unknown>): SocketInstance {
    return net.createConnection(options);
  }

  createSocket(
    _req: ClientRequest,
    options: Record<string, unknown>,
    cb: (err: Error | null, socket?: SocketInstance) => void,
  ): void {
    try {
      // Node passes the agent's keep-alive delay into `createConnection`.
      const connectOpts = this.keepAlive
        ? { ...options, keepAlive: true, keepAliveInitialDelay: this.keepAliveMsecs }
        : options;
      cb(null, this.createConnection(connectOpts));
    } catch (err) {
      cb(err as Error);
    }
  }

  createConnection(options: Record<string, unknown>): SocketInstance {
    const socket = this._createRawSocket(options);
    const name = this.getName(options);
    if (!this.sockets[name]) {
      this.sockets[name] = [];
    }
    ArrayPrototypePush(this.sockets[name], socket);
    this.#trackedSockets.add(socket);
    this.totalSocketCount++;
    const onFree = (): void => {
      this.#onFree(socket, name, options);
    };
    const onClose = (): void => {
      this.#removeFromList(this.sockets, name, socket);
      this.#removeFromList(this.freeSockets, name, socket);
      if (this.#trackedSockets.delete(socket)) {
        this.totalSocketCount = Math.max(0, this.totalSocketCount - 1);
      }
      this.#pumpQueue(name);
    };
    const onRemove = (): void => {
      // CONNECT and upgrade take the socket out of the pool.
      this.removeSocket(socket, options);
      socket.removeListener('close', onClose);
      socket.removeListener('timeout', onTimeout);
      socket.removeListener('agentRemove', onRemove);
    };
    const onTimeout = (): void => {
      const free = this.freeSockets;
      const names = ObjectKeys(free);
      for (let i = 0; i < names.length; i++) {
        if (ArrayPrototypeIndexOf(free[names[i]], socket) >= 0) {
          socket.destroy();
          return;
        }
      }
    };
    socket.once('close', onClose);
    socket.on('free', onFree);
    socket.on('timeout', onTimeout);
    socket.on('agentRemove', onRemove);
    return socket;
  }

  #onFree(socket: SocketInstance, name: string, options: Record<string, unknown>): void {
    this.emit('free', socket, options);
    if (!socket.writable) {
      socket.destroy();
      return;
    }
    const q = this.requests[name];
    if (q && q.length > 0) {
      if (hasPendingRead(socket)) {
        socket.destroy();
        return;
      }
      while (q.length > 0) {
        const next = q.shift()!;
        if (q.length === 0) {
          delete this.requests[name];
        }
        if (next.req.destroyed) continue;
        if (!this.sockets[name]) {
          this.sockets[name] = [];
        }
        if (ArrayPrototypeIndexOf(this.sockets[name], socket) < 0) {
          ArrayPrototypePush(this.sockets[name], socket);
        }
        asyncResetHandle(socket);
        next.req.reusedSocket = true;
        next.req._attachSocket(socket, this, name, next.options);
        return;
      }
    }
    if (this.keepAlive && !socket.writableEnded && (this.freeSockets[name]?.length ?? 0) < this.maxFreeSockets) {
      if (!this.freeSockets[name]) {
        this.freeSockets[name] = [];
      }
      if (!this.keepSocketAlive(socket)) {
        socket.destroy();
        return;
      }
      this.#removeFromList(this.sockets, name, socket);
      ArrayPrototypePush(this.freeSockets[name], socket);
      socket[asyncIdSymbol] = -1;
      socket.on('error', freeSocketErrorListener);
      socket._httpMessage = null;
      return;
    }
    socket.destroy();
  }

  keepSocketAlive(socket: SocketInstance): boolean {
    socket.setKeepAlive(true, this.keepAliveMsecs);
    socket.unref();
    let agentTimeout = this.options.timeout && this.options.timeout > 0 ? this.options.timeout : 0;
    let canKeep = true;
    const message = socket._httpMessage as { res?: IncomingMessage | null } | null;
    const hintHeader = message?.res?.headers['keep-alive'];
    if (typeof hintHeader === 'string') {
      const hint = /^timeout=(\d+)/.exec(hintHeader)?.[1];
      if (hint) {
        let serverHint = NumberParseInt(hint, 10) * 1000 - this.agentKeepAliveTimeoutBuffer;
        serverHint = serverHint > 0 ? serverHint : 0;
        if (serverHint === 0) {
          canKeep = false;
        } else if (agentTimeout === 0 || serverHint < agentTimeout) {
          agentTimeout = serverHint;
        }
      }
    }
    if (socket.timeout !== agentTimeout) {
      setSocketTimeout(socket, agentTimeout);
    }
    return canKeep;
  }

  addRequest(
    req: ClientRequest,
    options: Record<string, unknown> | string,
    port?: number,
    localAddress?: string,
  ): void {
    let opts: Record<string, unknown>;
    if (typeof options === 'string') {
      opts = { host: options, port, localAddress };
    } else {
      opts = options;
    }
    const name = this.getName(opts);
    const freeList = this.freeSockets[name];
    if (freeList && freeList.length > 0) {
      while (freeList.length > 0) {
        const socket = this.scheduling === 'fifo' ? freeList.shift()! : freeList.pop()!;
        if (freeList.length === 0) {
          delete this.freeSockets[name];
        }
        if (!socket.destroyed && socket.writable && !socket.writableEnded && !hasPendingRead(socket)) {
          socket.removeListener('error', freeSocketErrorListener);
          socket.ref();
          asyncResetHandle(socket);
          if (!this.sockets[name]) {
            this.sockets[name] = [];
          }
          ArrayPrototypePush(this.sockets[name], socket);
          req.reusedSocket = true;
          req._attachSocket(socket, this, name, opts);
          return;
        }
        if (hasPendingRead(socket) && !socket.destroyed) {
          socket.destroy();
        }
      }
    }

    const active = this.sockets[name]?.length ?? 0;
    if (active < this.maxSockets && this.totalSocketCount < this.maxTotalSockets) {
      this.createSocket(req, opts, (err, socket) => {
        if (err || !socket) {
          req.destroy(err ?? new Error('socket creation failed'));
          return;
        }
        req._attachSocket(socket, this, name, opts);
      });
      return;
    }

    if (!this.requests[name]) {
      this.requests[name] = [];
    }
    ArrayPrototypePush(this.requests[name], { req, options: opts });
  }

  removeSocket(socket: SocketInstance, options: Record<string, unknown>): void {
    const name = this.getName(options);
    this.#removeFromList(this.sockets, name, socket);
    this.#removeFromList(this.freeSockets, name, socket);
    if (this.#trackedSockets.delete(socket)) {
      this.totalSocketCount = Math.max(0, this.totalSocketCount - 1);
    }
    this.#pumpQueue(name);
  }

  _releaseSocket(socket: SocketInstance, name: string, keepAlive: boolean): void {
    // Node leaves the socket in `sockets` until the response `end` handler has
    // run. `free` is what moves it into the pool, on the following tick.
    if (socket.destroyed || !socket.writable) {
      this.#pumpQueue(name);
      return;
    }
    if (!keepAlive) {
      socket.destroy();
      return;
    }
    socket.emit('free');
  }

  destroy(): void {
    for (const key of ObjectKeys(this.sockets)) {
      const list = ArrayPrototypeSlice(this.sockets[key]);
      delete this.sockets[key];
      for (let i = 0; i < list.length; i++) {
        list[i].destroy();
      }
    }
    for (const key of ObjectKeys(this.freeSockets)) {
      const list = ArrayPrototypeSlice(this.freeSockets[key]);
      delete this.freeSockets[key];
      for (let i = 0; i < list.length; i++) {
        list[i].destroy();
      }
    }
    for (const key of ObjectKeys(this.requests)) {
      delete this.requests[key];
    }
    this.#trackedSockets.clear();
    this.totalSocketCount = 0;
  }
}

const globalAgent = new Agent({ keepAlive: true, scheduling: 'lifo', timeout: 5000 });

// ---------------------------------------------------------------------------
// ClientRequest
// ---------------------------------------------------------------------------

export interface RequestOptions {
  protocol?: string | null;
  host?: string | null;
  hostname?: string | null;
  port?: number | string | null;
  defaultPort?: number;
  method?: string;
  path?: string;
  headers?: Record<string, HeaderValue> | unknown[];
  auth?: string | null;
  uniqueHeaders?: readonly string[];
  joinDuplicateHeaders?: boolean;
  agent?: Agent | boolean | null;
  socketPath?: string;
  timeout?: number;
  setHost?: boolean;
  setDefaultHeaders?: boolean;
  highWaterMark?: number;
  maxHeadersCount?: number;
  signal?: AbortSignal;
  agentKeepAliveTimeoutBuffer?: number;
  createConnection?: (options: Record<string, unknown>) => SocketInstance;
  httpValidation?: string;
  insecureHTTPParser?: boolean;
}

class ClientRequest extends OutgoingMessage {
  method: string;
  #path = '/';
  host: string;
  maxHeadersCount: number | null = null;
  joinDuplicateHeaders: boolean | undefined;

  get path(): string {
    return this.#path;
  }

  set path(value: string) {
    const path = String(value);
    if (RegExpPrototypeExec(INVALID_PATH_REGEX, path) !== null) {
      throw new ERR_UNESCAPED_CHARACTERS('Request path');
    }
    this.#path = path;
  }
  protocol: string;
  reusedSocket = false;
  res: IncomingMessage | null = null;
  aborted = false;
  timeout: number | undefined;
  timeoutCb: (() => void) | null = null;

  #parser: HttpParser | null = null;
  #abortListener: { [Symbol.dispose](): void } | undefined;
  agent: Agent | null = null;
  #agent: Agent | null = null;
  #agentName = '';
  #queuedOps: Array<() => void> = [];
  #responseEnded = false;
  #released = false;
  #hadSocketError = false;
  #socketListeners: {
    data: (chunk: Buffer) => void;
    end: () => void;
    error: (err: Error) => void;
    timeout: () => void;
    close: () => void;
  } | null = null;

  constructor(input: string | URL | RequestOptions, options?: RequestOptions | ((res: IncomingMessage) => void), cb?: (res: IncomingMessage) => void) {
    super();

    let opts: RequestOptions;
    let callback = cb;
    let pathIsFromURL = false;

    if (typeof input === 'string') {
      pathIsFromURL = true;
      const base = requestOptionsFromURL(new URL(input));
      if (typeof options === 'function') {
        opts = base;
        callback = options;
      } else {
        if (options && ArrayPrototypeIndexOf(ObjectKeys(options), 'path') >= 0) {
          pathIsFromURL = false;
        }
        opts = ObjectAssign(base, options);
      }
    } else if (input instanceof URL) {
      pathIsFromURL = true;
      const base = requestOptionsFromURL(input);
      if (typeof options === 'function') {
        opts = base;
        callback = options;
      } else {
        if (options && ArrayPrototypeIndexOf(ObjectKeys(options), 'path') >= 0) {
          pathIsFromURL = false;
        }
        opts = ObjectAssign(base, options);
      }
    } else {
      opts = input ?? {};
      if (typeof options === 'function') {
        callback = options;
      }
    }

    const protocol = opts.protocol || 'http:';
    if (protocol !== 'http:' && protocol !== 'https:') {
      throw new ERR_INVALID_PROTOCOL(protocol, 'http:');
    }

    if (opts.method != null) {
      validateString(opts.method, 'options.method');
    }
    const method = opts.method ? StringPrototypeToUpperCase(opts.method) : 'GET';
    if (!checkIsHttpToken(method)) {
      throw new ERR_INVALID_HTTP_TOKEN('Method', method);
    }
    if (opts.insecureHTTPParser !== undefined) {
      validateBoolean(opts.insecureHTTPParser, 'options.insecureHTTPParser');
    }
    this.insecureHTTPParser = opts.insecureHTTPParser;
    if (opts.httpValidation !== undefined) {
      validateOneOf(opts.httpValidation, 'options.httpValidation', ['strict', 'relaxed', 'insecure']);
      if (opts.insecureHTTPParser !== undefined) {
        throw new ERR_INVALID_ARG_VALUE(
          'options.httpValidation',
          opts.httpValidation,
          'cannot be used together with options.insecureHTTPParser',
        );
      }
    }
    this.httpValidation = opts.httpValidation;
    if (opts.joinDuplicateHeaders !== undefined) {
      validateBoolean(opts.joinDuplicateHeaders, 'options.joinDuplicateHeaders');
    }
    this.joinDuplicateHeaders = opts.joinDuplicateHeaders;
    this._setUniqueHeaders(opts.uniqueHeaders);
    if (opts.timeout !== undefined) {
      validateNumber(opts.timeout, 'timeout');
      if (opts.timeout < 0 || !NumberIsFinite(opts.timeout)) {
        throw new ERR_OUT_OF_RANGE('timeout', 'a non-negative finite number', opts.timeout);
      }
      this.timeout = opts.timeout > TIMEOUT_MAX ? TIMEOUT_MAX : opts.timeout;
    }

    let path = opts.path || '/';
    // A CONNECT target taken from a URL loses the slash that URL parsing added.
    if (method === 'CONNECT' && pathIsFromURL && path.charCodeAt(0) === 0x2f) {
      path = path.slice(1) || '/';
    }
    if (RegExpPrototypeExec(INVALID_PATH_REGEX, path) !== null) {
      throw new ERR_UNESCAPED_CHARACTERS('Request path');
    }

    this.protocol = protocol;
    this.method = method;
    this.path = path;
    if (typeof opts.maxHeadersCount === 'number') {
      this.maxHeadersCount = opts.maxHeadersCount;
    }
    const host = validateHost(opts.hostname, 'hostname') || validateHost(opts.host, 'host') || 'localhost';
    const defaultPort = opts.defaultPort ?? 80;
    const port = opts.port !== undefined && opts.port !== null && opts.port !== ''
      ? Number(opts.port)
      : defaultPort;
    this.host = host;
    if (typeof opts.highWaterMark === 'number') {
      this[kHighWaterMark] = opts.highWaterMark;
      // Writable was constructed with the default mark. Path B (no bytes on the
      // socket yet) compares the buffered length with this value.
      this._writableState.highWaterMark = opts.highWaterMark;
    }
    let activeAgent: Agent | null;
    if (opts.agent === false) {
      activeAgent = null;
    } else if (opts.agent === null || opts.agent === undefined) {
      activeAgent = typeof opts.createConnection === 'function' ? null : globalAgent;
    } else if (typeof opts.agent !== 'object' || typeof (opts.agent as Agent).addRequest !== 'function') {
      throw new ERR_INVALID_ARG_TYPE('options.agent', ['Agent-like Object', 'undefined', 'false'], opts.agent);
    } else {
      activeAgent = opts.agent;
    }
    this.agent = activeAgent;
    this.#agent = activeAgent;
    this.shouldKeepAlive = Boolean(
      activeAgent && (activeAgent.keepAlive || activeAgent.maxSockets < Infinity),
    );

    if (method === 'GET' || method === 'HEAD' || method === 'DELETE' || method === 'OPTIONS' || method === 'TRACE' || method === 'CONNECT') {
      this.useChunkedEncodingByDefault = false;
    }
    if (opts.setDefaultHeaders === false) {
      this._removedConnection = true;
      this._removedContLen = true;
      this._removedTE = true;
    }
    const setHost = opts.setHost !== undefined ? Boolean(opts.setHost) : opts.setDefaultHeaders !== false;

    const headersIsArray = ArrayIsArray(opts.headers);
    if (opts.headers) {
      if (ArrayIsArray(opts.headers)) {
        const arr = opts.headers;
        for (let i = 0; i < arr.length; i++) {
          const item = arr[i];
          if (ArrayIsArray(item) && item.length >= 2) {
            const name = String(item[0]);
            const val = item[1] as HeaderValue;
            const lower = StringPrototypeToLowerCase(name);
            if (lower === 'cookie' && this._headers[lower] !== undefined) {
              const prev = this._headers[lower][1];
              const prevStr = ArrayIsArray(prev) ? prev.join('; ') : String(prev);
              const nextStr = ArrayIsArray(val) ? val.join('; ') : String(val);
              this.setHeader(name, `${prevStr}; ${nextStr}`);
            } else if (lower === 'cookie' && ArrayIsArray(val)) {
              this.setHeader(name, val.join('; '));
            } else {
              this.appendHeader(name, val);
            }
          } else if (i + 1 < arr.length && typeof item === 'string') {
            this.appendHeader(item, arr[i + 1] as HeaderValue);
            i++;
          }
        }
      } else {
        const record = opts.headers as Record<string, HeaderValue>;
        const keys = ObjectKeys(record);
        for (let i = 0; i < keys.length; i++) {
          const k = keys[i];
          const val = record[k];
          if (StringPrototypeToLowerCase(k) === 'cookie' && ArrayIsArray(val)) {
            this.setHeader(k, val.join('; '));
          } else {
            if (StringPrototypeToLowerCase(k) === 'host') {
              validateString(val, 'options.headers.host');
            }
            this.setHeader(k, val);
          }
        }
      }
    }

    if (!headersIsArray && this._headers.host === undefined && setHost) {
      const hostHeader = method === 'CONNECT' && opts.path
        ? String(this.path)
        : (port === defaultPort ? host : `${host}:${port}`);
      this.setHeader('Host', hostHeader);
    }

    if (!headersIsArray && opts.auth && this._headers.authorization === undefined) {
      const encoded = Buffer.from(opts.auth).toString('base64');
      this.setHeader('Authorization', `Basic ${encoded}`);
    }

    if (typeof callback === 'function') {
      this.once('response', callback);
    }

    if (opts.signal !== undefined) {
      const sig = opts.signal;
      if (sig.aborted) {
        process.nextTick(() => {
          this.destroy(new AbortError(undefined, { cause: sig.reason }));
        });
        return;
      }
      this.#abortListener = addAbortListener(sig, () => {
        this.destroy(new AbortError(undefined, { cause: sig.reason }));
      });
    }

    const connectOpts = copyRecord(opts);
    // `opts.path` is the request URL. `net.connect` treats `path` as a Unix socket.
    // The request already listens for `signal`; the socket must not add a second one.
    if (opts.socketPath) {
      connectOpts.path = opts.socketPath;
    } else {
      delete connectOpts.path;
      connectOpts.host = host;
      connectOpts.port = port;
    }
    delete connectOpts.signal;
    // The request applies `timeout` once the socket is attached. Leaving it on
    // the connect options starts a second timer, and both fire.
    delete connectOpts.timeout;
    connectOpts.encoding = null;

    if (typeof opts.createConnection === 'function') {
      let attached = false;
      const oncreate = (err: Error | null, socket?: SocketInstance): void => {
        if (err) {
          this.destroy(err);
        } else if (socket && !attached) {
          attached = true;
          this._attachSocket(socket, null, '', connectOpts);
        }
      };
      const socket = (opts.createConnection as (options: Record<string, unknown>, cb: (err: Error | null, socket?: SocketInstance) => void) => SocketInstance | undefined)(connectOpts, oncreate);
      if (socket && !attached) {
        attached = true;
        this._attachSocket(socket, null, '', connectOpts);
      }
    } else if (activeAgent) {
      activeAgent.addRequest(this, connectOpts);
    } else {
      const socket = net.createConnection(connectOpts);
      this._attachSocket(socket, null, '', connectOpts);
    }
  }

  _write(chunk: unknown, encoding: string, callback: (err?: Error | null) => void): void {
    if (!this.socket && !this.destroyed) {
      ArrayPrototypePush(this.#queuedOps, () => super._write(chunk, encoding, callback));
      return;
    }
    super._write(chunk, encoding, callback);
  }

  _final(callback: (err?: Error | null) => void): void {
    if (!this.socket && !this.destroyed) {
      ArrayPrototypePush(this.#queuedOps, () => super._final(callback));
      return;
    }
    super._final(callback);
  }

  #responseOnTimeout = (): void => {
    this.res?.emit('timeout');
  };

  #detachSocketListeners(): void {
    const socket = this.socket;
    const listeners = this.#socketListeners;
    if (socket && listeners) {
      socket.removeListener('data', listeners.data);
      socket.removeListener('end', listeners.end);
      socket.removeListener('error', listeners.error);
      socket.removeListener('timeout', listeners.timeout);
      socket.removeListener('close', listeners.close);
    }
    this.#socketListeners = null;
  }

  _attachSocket(
    socket: SocketInstance,
    agent: Agent | null,
    agentName: string,
    _connectOpts?: Record<string, unknown>,
  ): void {
    this.socket = socket;
    this.connection = socket;
    socket._httpMessage = this;
    this.#agent = agent;
    this.agent = agent;
    this.#agentName = agentName;

    this.#parser = new HttpParser(
      'response',
      socket,
      (res, head) => {
        this.res = res;
        if (this.method === 'CONNECT' || res.statusCode === 101) {
          this.#handoffTunnel(res, head);
          return true;
        }
        if (res.statusCode !== null && res.statusCode >= 100 && res.statusCode < 200 && res.statusCode !== 101) {
          this.emit('information', {
            statusCode: res.statusCode,
            statusMessage: res.statusMessage,
            httpVersion: res.httpVersion,
            httpVersionMajor: res.httpVersionMajor,
            httpVersionMinor: res.httpVersionMinor,
            headers: res.headers,
            rawHeaders: res.rawHeaders,
          });
          return;
        }
        const connHdr = StringPrototypeToLowerCase(String(res.headers.connection ?? ''));
        const resKeepAlive = res.httpVersionMajor === 1 && res.httpVersionMinor === 0
          ? connHdr === 'keep-alive'
          : connHdr !== 'close';
        if (this.shouldKeepAlive && !resKeepAlive) {
          this.shouldKeepAlive = false;
        }
        res.req = this;
        // Node registers this before `response`, so it runs before the user
        // `end` handler and the socket stays in `agent.sockets` until the next tick.
        res.on('end', () => {
          this.#responseOnEnd(res, socket);
        });
        this.once('finish', () => {
          if (this.shouldKeepAlive && this.#responseEnded && !this.#released) {
            this.#responseKeepAlive(res, socket);
          }
        });
        socket.on('timeout', this.#responseOnTimeout);
        if (this.aborted || !this.emit('response', res)) {
          res._dump();
        }
      },
      () => {
        // The socket is released from the response `end` handler, after the
        // body has been consumed. Parser completion can land before that.
      },
      (err) => {
        this.#hadSocketError = true;
        this.destroy(err);
      },
      () => this.method === 'HEAD',
      IncomingMessage,
      headerValidationMode(this.httpValidation, this.insecureHTTPParser),
      () => this.maxHeadersCount,
      this.joinDuplicateHeaders === true,
    );
    (socket as SocketInstance & { parser: object | null }).parser = this.#parser;

    const onData = (chunk: Buffer): void => {
      this.#parser?.feed(chunk);
    };
    const onEnd = (): void => {
      // An incomplete or malformed response is a parse error. A socket that
      // closes before any response byte is a hang-up.
      this.#parser?.eof();
      if (!this.res && !this.#hadSocketError) {
        this.#hangUp(socket);
      }
    };
    const onError = (err: Error): void => {
      this.#hadSocketError = true;
      this.destroy(err);
    };
    const onTimeout = (): void => {
      this.emit('timeout');
    };
    this.timeoutCb = onTimeout;
    const onClose = (): void => {
      this.#abortListener?.[Symbol.dispose]();
      this.#abortListener = undefined;
      this.#detachSocketListeners();
      if (!this.res && !this.#hadSocketError && !this.destroyed) {
        this.#hangUp(socket);
        return;
      }
      if (this.res && !this.res.complete && !this.res.aborted) {
        this.res.aborted = true;
        this.res.emit('aborted');
        if (this.res.listenerCount('error') > 0) {
          this.res.destroy(createAbortedError());
        } else {
          this.res.destroy();
        }
      }
      if (!this.destroyed) {
        this.emit('close');
      }
    };
    this.#socketListeners = {
      data: onData,
      end: onEnd,
      error: onError,
      timeout: onTimeout,
      close: onClose,
    };
    socket.on('data', onData);
    socket.on('end', onEnd);
    socket.on('error', onError);
    const agentTimeout = this.#agent?.options.timeout;
    if (this.timeout !== undefined || (agentTimeout !== undefined && agentTimeout > 0)) {
      // Node listens once: a later socket timeout must not emit `timeout` again.
      socket.once('timeout', onTimeout);
    }
    socket.on('close', onClose);
    const timeout = this.timeout ?? (agentTimeout && agentTimeout > 0 ? agentTimeout : undefined);
    if (timeout !== undefined) {
      setSocketTimeout(socket, timeout);
    }

    if (this.#queuedOps.length > 0) {
      const ops = this.#queuedOps;
      this.#queuedOps = [];
      for (let i = 0; i < ops.length; i++) {
        ops[i]();
      }
    }

    process.nextTick(() => {
      this.emit('socket', socket);
    });
  }

  _implicitHeader(): void {
    this._header = this._buildHeaderBlock(`${this.method} ${this.path} HTTP/1.1`);
    this.headersSent = true;
  }

  setNoDelay(noDelay?: boolean): void {
    this.socket?.setNoDelay(noDelay);
  }

  clearTimeout(cb?: () => void): this {
    return this.setTimeout(0, cb);
  }

  setSocketKeepAlive(enable?: boolean, initialDelay?: number): void {
    this.socket?.setKeepAlive(enable, initialDelay);
  }

  abort(): void {
    if (this.aborted) return;
    this.aborted = true;
    // Node emits `abort` on the next tick, after the caller finishes the
    // current turn. `test-http-abort-stream-end.js` resets its byte count
    // after calling abort(), and the abort listener must see that reset.
    process.nextTick(() => {
      this.emit('abort');
    });
    if (this.res && !this.res.complete && !this.res.aborted) {
      this.res.aborted = true;
      this.res.emit('aborted');
      if (this.res.listenerCount('error') > 0) {
        this.res.destroy(createAbortedError());
      } else {
        this.res.destroy();
      }
    }
    this.destroy();
  }

  #handoffTunnel(res: IncomingMessage, head: Buffer): void {
    const socket = this.socket;
    if (!socket) return;
    this.#detachSocketListeners();
    socket.removeListener('timeout', this.#responseOnTimeout);
    this.#parser = null;
    (socket as SocketInstance & { parser: object | null }).parser = null;
    socket._httpMessage = null;
    // The agent drops the socket from its pool; the tunnel owns it now.
    socket.emit('agentRemove');
    const eventName = this.method === 'CONNECT' ? 'connect' : 'upgrade';
    if (this.listenerCount(eventName) > 0) {
      this.emit(eventName, res, socket, head);
      this.destroyed = true;
      this.emit('close');
    } else if (!socket.destroyed) {
      socket.destroy();
    }
    this.#agent = null;
  }

  #hangUp(socket: SocketInstance): void {
    // Node emits `socket hang up` synchronously, while the agent still lists
    // the socket. `destroy()` would defer the error until after `close`.
    this.#hadSocketError = true;
    this.#detachSocketListeners();
    this.emit('error', createHangUpError());
    this.destroyed = true;
    this.emit('close');
    if (!socket.destroyed) {
      socket.destroy();
    }
  }

  #responseOnEnd(res: IncomingMessage, socket: SocketInstance): void {
    socket.removeListener('timeout', this.#responseOnTimeout);
    this.#abortListener?.[Symbol.dispose]();
    this.#abortListener = undefined;
    this.#responseEnded = true;
    if (!this.shouldKeepAlive) {
      if (socket.writable) {
        if (typeof socket.destroySoon === 'function') {
          socket.destroySoon();
        } else {
          socket.end();
        }
      }
      return;
    }
    if (this.writableFinished && !res.aborted) {
      this.#responseKeepAlive(res, socket);
    }
  }

  #responseKeepAlive(res: IncomingMessage, socket: SocketInstance): void {
    if (this.#released) return;
    this.#released = true;
    if (this.timeoutCb) {
      setSocketTimeout(socket, 0, this.timeoutCb);
      this.timeoutCb = null;
    }
    this.#detachSocketListeners();
    res.socket = undefined;
    res.connection = undefined;
    this.destroyed = true;
    const ag = this.#agent;
    const name = this.#agentName;
    this.#agent = null;
    const keepAlive = this.shouldKeepAlive && !socket.destroyed;
    process.nextTick(() => {
      this.emit('close');
      if (ag) {
        ag._releaseSocket(socket, name, keepAlive);
      } else if (keepAlive && !socket.destroyed) {
        socket.emit('free');
      } else if (!socket.destroyed) {
        socket.destroy();
      }
    });
  }

  _destroy(err: Error | null, callback: (err?: Error | null) => void): void {
    this.#abortListener?.[Symbol.dispose]();
    this.#abortListener = undefined;
    this.#detachSocketListeners();
    this.#queuedOps = [];
    if (this.socket) {
      this.socket._httpMessage = null;
    }
    if (this.socket && !this.socket.destroyed) {
      this.socket.destroy();
    }
    callback(err);
  }
}

// ---------------------------------------------------------------------------
// Server
// ---------------------------------------------------------------------------

export interface HttpServerOptions {
  IncomingMessage?: typeof IncomingMessage;
  ServerResponse?: typeof ServerResponse;
  keepAliveTimeout?: number;
  keepAliveTimeoutBuffer?: number;
  headersTimeout?: number;
  requestTimeout?: number;
  connectionsCheckingInterval?: number;
  maxHeaderSize?: number;
  highWaterMark?: number;
  noDelay?: boolean;
  shouldUpgradeCallback?: (req: IncomingMessage) => boolean;
  httpValidation?: string;
  insecureHTTPParser?: boolean;
  rejectNonStandardBodyWrites?: boolean;
  requireHostHeader?: boolean;
  joinDuplicateHeaders?: boolean;
  uniqueHeaders?: readonly string[];
}

type RequestListener = (req: IncomingMessage, res: ServerResponse) => void;

class Server extends NetServer {
  timeout = 0;
  keepAliveTimeout = 5000;
  keepAliveTimeoutBuffer = 1000;
  headersTimeout = 60000;
  requestTimeout = 300000;
  connectionsCheckingInterval = 30000;
  maxHeadersCount: number | null = null;
  maxRequestsPerSocket = 0;
  shouldUpgradeCallback: (req: IncomingMessage) => boolean = () => false;
  httpValidation: string | undefined;
  insecureHTTPParser: boolean | undefined;
  rejectNonStandardBodyWrites = false;
  requireHostHeader = true;
  joinDuplicateHeaders: boolean | undefined;
  uniqueHeaders: Set<string> | null = null;
  httpAllowHalfOpen = false;

  constructor(options?: HttpServerOptions | RequestListener, requestListener?: RequestListener) {
    let opts: HttpServerOptions = {};
    if (options != null && typeof options === 'object') {
      opts = options;
    }
    super({ allowHalfOpen: true, noDelay: opts.noDelay ?? true, highWaterMark: opts.highWaterMark });
    initHttpServer(this, options, requestListener);
  }

  setTimeout(msecs?: number | (() => void), callback?: () => void): this {
    if (typeof msecs === 'function') {
      this.on('timeout', msecs);
    } else {
      this.timeout = msecs ?? 0;
      if (callback) {
        validateFunction(callback, 'callback');
        this.on('timeout', callback);
      }
    }
    return this;
  }

  closeAllConnections(): void {
    const state = httpServerState(this);
    state.activeSockets.forEach((sock) => {
      sock.destroy();
    });
    state.activeSockets.clear();
    state.idleSockets.clear();
  }

  closeIdleConnections(): void {
    const state = httpServerState(this);
    state.timeouts.forEach((info, sock) => {
      // Node treats a connection as idle when the parser has finished the
      // last message, or when the client has not sent any byte yet.
      if (info.lastMessageStart !== 0 && info.receivedData) return;
      const message = sock._httpMessage as { finished?: boolean } | null;
      if (message && !message.finished) return;
      sock.destroy();
    });
  }

  _dropSocketIfClosing(socket: SocketInstance): void {
    if (!httpServerState(this).closingHttp || socket.destroyed) return;
    // A `data` listener takes the socket back from the parser. The client may
    // still send bytes after this response, so wait until that side ends.
    const parser = (socket as SocketInstance & { parser?: { _consumed?: boolean } | null }).parser;
    if (parser && parser._consumed === false) {
      socket.once('end', () => {
        if (!socket.destroyed) socket.destroy();
      });
      return;
    }
    // `finish` can run before the socket write callback. End the socket so
    // that write can complete, then the connection closes.
    if (typeof socket.destroySoon === 'function') {
      socket.destroySoon();
    } else {
      socket.end();
    }
  }

  close(cb?: (err?: Error) => void): this {
    // A response that finishes after close() must drop its keep-alive socket,
    // or `close` never fires. Duplex tests never call `listen()` or `close()`,
    // so this flag stays false and those sockets can be reused.
    const state = httpServerState(this);
    state.closingHttp = true;
    clearInterval(state.connectionsTimer);
    super.close(cb);
    this.closeIdleConnections();
    return this;
  }
}

function initHttpServer(
  self: Server,
  options?: HttpServerOptions | RequestListener,
  requestListener?: RequestListener,
): void {
  let opts: HttpServerOptions = {};
  let listener = requestListener;
  if (typeof options === 'function') {
    listener = options;
  } else if (options != null) {
    validateObject(options, 'options');
    opts = options;
  }

  self.timeout = 0;
  self.keepAliveTimeout = 5000;
  self.keepAliveTimeoutBuffer = 1000;
  self.requestTimeout = 300000;
  self.headersTimeout = 60000;
  self.connectionsCheckingInterval = 30000;
  self.maxHeadersCount = null;
  self.maxRequestsPerSocket = 0;
  self.httpAllowHalfOpen = false;

  if (opts.insecureHTTPParser !== undefined) {
    validateBoolean(opts.insecureHTTPParser, 'options.insecureHTTPParser');
  }
  self.insecureHTTPParser = opts.insecureHTTPParser;
  if (opts.httpValidation !== undefined) {
    validateOneOf(opts.httpValidation, 'options.httpValidation', ['strict', 'relaxed', 'insecure']);
    if (opts.insecureHTTPParser !== undefined) {
      throw new ERR_INVALID_ARG_VALUE(
        'options.httpValidation',
        opts.httpValidation,
        'cannot be used together with options.insecureHTTPParser',
      );
    }
  }
  self.httpValidation = opts.httpValidation;
  if (opts.rejectNonStandardBodyWrites !== undefined) {
    validateBoolean(opts.rejectNonStandardBodyWrites, 'options.rejectNonStandardBodyWrites');
    self.rejectNonStandardBodyWrites = opts.rejectNonStandardBodyWrites;
  } else {
    self.rejectNonStandardBodyWrites = false;
  }
  if (opts.requireHostHeader !== undefined) {
    validateBoolean(opts.requireHostHeader, 'options.requireHostHeader');
    self.requireHostHeader = opts.requireHostHeader;
  } else {
    self.requireHostHeader = true;
  }
  if (opts.joinDuplicateHeaders !== undefined) {
    validateBoolean(opts.joinDuplicateHeaders, 'options.joinDuplicateHeaders');
  }
  self.joinDuplicateHeaders = opts.joinDuplicateHeaders;
  self.uniqueHeaders = parseUniqueHeaders(opts.uniqueHeaders);

  if (opts.keepAliveTimeout !== undefined) {
    validateInteger(opts.keepAliveTimeout, 'keepAliveTimeout', 0);
    self.keepAliveTimeout = opts.keepAliveTimeout;
  }
  if (opts.keepAliveTimeoutBuffer !== undefined) {
    validateInteger(opts.keepAliveTimeoutBuffer, 'keepAliveTimeoutBuffer', 0);
    self.keepAliveTimeoutBuffer = opts.keepAliveTimeoutBuffer;
  }
  if (opts.requestTimeout !== undefined) {
    validateInteger(opts.requestTimeout, 'requestTimeout', 0);
    self.requestTimeout = opts.requestTimeout;
  }
  if (opts.headersTimeout !== undefined) {
    validateInteger(opts.headersTimeout, 'headersTimeout', 0);
    self.headersTimeout = opts.headersTimeout;
  } else {
    self.headersTimeout = self.requestTimeout < 60000 ? self.requestTimeout : 60000;
  }
  if (self.requestTimeout > 0 && self.headersTimeout > 0 && self.headersTimeout > self.requestTimeout) {
    throw new ERR_OUT_OF_RANGE('headersTimeout', '<= requestTimeout', self.headersTimeout);
  }
  if (opts.connectionsCheckingInterval !== undefined) {
    validateInteger(opts.connectionsCheckingInterval, 'connectionsCheckingInterval', 0);
    self.connectionsCheckingInterval = opts.connectionsCheckingInterval;
  }
  if (opts.shouldUpgradeCallback !== undefined) {
    validateFunction(opts.shouldUpgradeCallback, 'options.shouldUpgradeCallback');
    self.shouldUpgradeCallback = opts.shouldUpgradeCallback;
  } else {
    self.shouldUpgradeCallback = function shouldUpgradeCallback(this: Server): boolean {
      return this.listenerCount('upgrade') > 0;
    };
  }

  httpServers.set(self, {
    activeSockets: new SafeSet(),
    idleSockets: new SafeSet(),
    timeouts: new Map(),
    connectionsTimer: undefined,
    closingHttp: false,
    IncomingMessage: (opts.IncomingMessage ?? IncomingMessage) as new (socket?: SocketInstance) => IncomingMessage,
    ServerResponse: (opts.ServerResponse ?? ServerResponse) as new (req: IncomingMessage) => ServerResponse,
  });

  if (typeof listener === 'function') {
    self.on('request', listener);
  }

  self.on('connection', (socket: SocketInstance) => {
    socket.setEncoding = () => {
      throw new ERR_HTTP_SOCKET_ENCODING();
    };
    const state = httpServerState(self);
    _connectionListener(self, socket, state.activeSockets, state.idleSockets);
  });

  // Node starts the checker when the server begins listening, so a server
  // that is never listened on can still be collected.
  self.on('listening', () => {
    const state = httpServerState(self);
    if (state.connectionsTimer !== undefined) {
      clearInterval(state.connectionsTimer);
    }
    const connectionsTimer = setInterval(() => {
      checkHttpConnections(self);
    }, self.connectionsCheckingInterval);
    connectionsTimer.unref();
    state.connectionsTimer = connectionsTimer;
    ObjectDefineProperty(self, kConnectionsCheckingInterval, {
      __proto__: null,
      value: connectionsTimer,
      writable: true,
      enumerable: false,
      configurable: true,
    });
  });
}

function checkHttpConnections(server: Server): void {
  const headersTimeout =
    NumberIsFinite(server.headersTimeout) && server.headersTimeout >= 0 ? server.headersTimeout : 0;
  const requestTimeout =
    NumberIsFinite(server.requestTimeout) && server.requestTimeout >= 0 ? server.requestTimeout : 0;
  if (headersTimeout === 0 && requestTimeout === 0) return;

  const now = Date.now();
  const state = httpServerState(server);
  const expired: SocketInstance[] = [];
  state.timeouts.forEach((info, socket) => {
    if (!info.active || info.lastMessageStart === 0) return;
    const headersExpired = !info.headersCompleted && headersTimeout > 0 &&
      now - info.lastMessageStart >= headersTimeout;
    const requestExpired = requestTimeout > 0 && now - info.lastMessageStart >= requestTimeout;
    if (headersExpired || requestExpired) {
      info.active = false;
      expired.push(socket);
    }
  });
  for (let i = 0; i < expired.length; i++) {
    onHttpRequestTimeout(expired[i]);
  }
}

function onHttpRequestTimeout(socket: SocketInstance): void {
  const err = new ERR_HTTP_REQUEST_TIMEOUT();
  const server = socket.server as (Emitter & { emit(event: string, ...args: unknown[]): boolean }) | null;
  if (server && server.emit('clientError', err, socket)) return;
  const message = socket._httpMessage as { headersSent?: boolean } | null;
  if (socket.writable && (!message || !message.headersSent)) {
    socket.write('HTTP/1.1 408 Request Timeout\r\nConnection: close\r\n\r\n');
  }
  if (!socket.destroyed) socket.destroy(err);
}

function _connectionListener(
  server: Emitter & {
    listening?: boolean;
    shouldUpgradeCallback?: (req: IncomingMessage) => boolean;
  },
  socket: SocketInstance,
  activeSockets: Set<SocketInstance>,
  idleSockets: Set<SocketInstance>,
): void {
  activeSockets.add(socket);
  idleSockets.add(socket);

  const storedTimeouts = httpServers.get(server)?.timeouts;
  const timeoutState: ConnTimeout = {
    lastMessageStart: Date.now(),
    headersCompleted: false,
    receivedData: false,
    active: true,
  };
  storedTimeouts?.set(socket, timeoutState);

  let currentReq: IncomingMessage | null = null;
  let currentRes: ServerResponse | null = null;
  const outgoing: ServerResponse[] = [];
  let requestsCount = 0;
  let keepAliveTimeoutSet = false;

  // An idle connection closes after `keepAliveTimeout`. The buffer leaves time for a
  // request the client sent just before the timeout it was told.
  const startKeepAliveTimeout = (): void => {
    const { keepAliveTimeout, keepAliveTimeoutBuffer } = server as Server;
    const wait = NumberIsFinite(keepAliveTimeout) && keepAliveTimeout >= 0 ? keepAliveTimeout : 0;
    const buffer = NumberIsFinite(keepAliveTimeoutBuffer) && keepAliveTimeoutBuffer >= 0
      ? keepAliveTimeoutBuffer : 1000;
    if (wait === 0 || socket.destroyed || typeof socket.setTimeout !== 'function') return;
    socket.setTimeout(wait + buffer);
    keepAliveTimeoutSet = true;
  };
  const resetSocketTimeout = (): void => {
    if (!keepAliveTimeoutSet) return;
    socket.setTimeout((server as Server).timeout || 0);
    keepAliveTimeoutSet = false;
  };
  // Nobody listens for the timeout: the connection goes.
  const onTimeout = (): void => {
    const message = socket._httpMessage as Emitter | null;
    const reqTimeout = currentReq !== null && !currentReq.complete && currentReq.emit('timeout', socket);
    const resTimeout = message ? message.emit('timeout', socket) : false;
    const serverTimeout = server.emit('timeout', socket);
    if (!reqTimeout && !resTimeout && !serverTimeout) socket.destroy();
  };
  if ((server as Server).timeout && typeof socket.setTimeout === 'function') {
    socket.setTimeout((server as Server).timeout);
  }
  socket.on('timeout', onTimeout);

  const detachHttp = (): void => {
    activeSockets.delete(socket);
    idleSockets.delete(socket);
    socket.removeListener('data', onData);
    socket.removeListener('end', onEnd);
    socket.removeListener('error', onError);
    socket.removeListener('close', onClose);
    socket.removeListener('timeout', onTimeout);
  };

  const stored = httpServers.get(server);
  const incoming = stored?.IncomingMessage
    ?? (server as { IncomingMessage?: new (socket?: SocketInstance) => IncomingMessage }).IncomingMessage
    ?? IncomingMessage;
  const Response = stored?.ServerResponse
    ?? (server as { ServerResponse?: new (req: IncomingMessage) => ServerResponse }).ServerResponse
    ?? ServerResponse;
  const serverValidation = headerValidationMode(
    (server as Server).httpValidation,
    (server as Server).insecureHTTPParser,
  );
  const parser = new HttpParser(
    'request',
    socket,
    (req, head) => {
      idleSockets.delete(socket);
      timeoutState.headersCompleted = true;
      resetSocketTimeout();
      const upgradeHeader = Boolean(req.headers.upgrade) &&
        /(?:^|,)\s*upgrade\s*(?:,|$)/i.test(String(req.headers.connection ?? ''));
      const wantsConnect = req.method === 'CONNECT';
      const wantsUpgrade = upgradeHeader && (
        server.shouldUpgradeCallback
          ? server.shouldUpgradeCallback(req)
          : server.listenerCount('upgrade') > 0
      );
      if (wantsConnect || wantsUpgrade) {
        req.upgrade = true;
        req.complete = true;
        detachHttp();
        // Node frees the parser before the upgrade listener runs, so
        // `socket.parser` is null by the time user code sees the socket.
        const upgraded = socket as SocketInstance & {
          parser?: { unconsume?: () => void } | null;
        };
        if (upgraded.parser && typeof upgraded.parser.unconsume === 'function') {
          upgraded.parser.unconsume();
        }
        upgraded.parser = null;
        const eventName = wantsConnect ? 'connect' : 'upgrade';
        if (server.listenerCount(eventName) > 0) {
          server.emit(eventName, req, socket, head);
        } else if (!socket.destroyed) {
          socket.destroy();
        }
        return true;
      }
      const res = new Response(req, {
        rejectNonStandardBodyWrites: (server as Server).rejectNonStandardBodyWrites,
      });
      res._keepAliveTimeout = (server as Server).keepAliveTimeout;
      res._maxRequestsPerSocket = (server as Server).maxRequestsPerSocket;
      // A pipelined request can arrive before the previous response finishes.
      // Node queues that response until the socket is free again.
      if (socket._httpMessage) {
        ArrayPrototypePush(outgoing, res);
      } else {
        res.assignSocket(socket);
      }
      currentReq = req;
      currentRes = res;

      res.on('finish', () => {
        currentReq = null;
        currentRes = null;
        // A body nobody read must not hold up the next request.
        if (!req._consumed && req.readableFlowing === null) req._dump();
        idleSockets.add(socket);
        res.detachSocket(socket);
        if (res._last && !socket.destroyed) {
          if (typeof socket.destroySoon === 'function') {
            socket.destroySoon();
          } else {
            socket.end();
          }
        } else {
          const next = outgoing.shift();
          if (next && !socket.destroyed) {
            next.assignSocket(socket);
          } else {
            startKeepAliveTimeout();
            if (typeof (server as Server)._dropSocketIfClosing === 'function') {
              (server as Server)._dropSocketIfClosing(socket);
            }
          }
        }
      });

      // RFC 7230: an HTTP/1.1 request without Host is 400, and the request
      // listener is not called. Node defaults `requireHostHeader` to true.
      const requireHost = (server as { requireHostHeader?: boolean }).requireHostHeader !== false;
      if (
        requireHost &&
        req.httpVersionMajor === 1 &&
        req.httpVersionMinor === 1 &&
        req.headers.host === undefined
      ) {
        res.writeHead(400, { Connection: 'close' });
        res.end();
        return;
      }

      const { maxRequestsPerSocket } = server as Server;
      if (maxRequestsPerSocket > 0 && req.httpVersionMajor === 1 && req.httpVersionMinor === 1) {
        requestsCount++;
        res.maxRequestsOnConnectionReached = maxRequestsPerSocket <= requestsCount;
        if (maxRequestsPerSocket < requestsCount) {
          server.emit('dropRequest', req, socket);
          res.writeHead(503);
          res.end();
          return;
        }
      }

      const expect = StringPrototypeToLowerCase(String(req.headers.expect ?? ''));
      if (expect === '100-continue') {
        if (server.listenerCount('checkContinue') > 0) {
          server.emit('checkContinue', req, res);
          return;
        }
        res.writeContinue();
      }
      server.emit('request', req, res);
    },
    () => {
      timeoutState.lastMessageStart = 0;
      timeoutState.active = false;
    },
    (err) => {
      onError(err);
    },
    () => false,
    incoming,
    serverValidation,
    () => (server as Server).maxHeadersCount,
    (server as Server).joinDuplicateHeaders === true,
    () => {
      timeoutState.lastMessageStart = Date.now();
      timeoutState.headersCompleted = false;
      timeoutState.receivedData = true;
      timeoutState.active = true;
    },
  );

  const onData = (chunk: Buffer): void => parser.feed(chunk);
  const onEnd = (): void => {
    if (!parser.eof()) return;
    // Node ends the socket when the client half-closes, unless
    // `httpAllowHalfOpen` leaves the writable side open until the last response.
    if ((server as Server).httpAllowHalfOpen) {
      if (currentRes && !currentRes.writableFinished) {
        currentRes._last = true;
      } else if (!socket.destroyed) {
        socket.end();
      }
      return;
    }
    if (!socket.destroyed) {
      socket.end();
    }
  };
  // Node's `socketOnError`: a parse failure or the socket's own error. With no
  // `clientError` listener it writes the 400 and destroys the socket with the error.
  const onError = (err: Error): void => {
    activeSockets.delete(socket);
    idleSockets.delete(socket);
    storedTimeouts?.delete(socket);
    socket.removeListener('error', onError);
    if (socket.listenerCount('error') === 0) socket.on('error', () => {});
    if (server.emit('clientError', err, socket)) return;
    const { code } = err as ParseError;
    const message = socket._httpMessage as { headersSent?: boolean } | null;
    if (socket.writable && (!message || !message.headersSent)) {
      let response = 'HTTP/1.1 400 Bad Request\r\nConnection: close\r\n\r\n';
      if (code === 'HPE_HEADER_OVERFLOW') {
        response = 'HTTP/1.1 431 Request Header Fields Too Large\r\nConnection: close\r\n\r\n';
      } else if (code === 'HPE_CHUNK_EXTENSIONS_OVERFLOW') {
        response = 'HTTP/1.1 413 Payload Too Large\r\nConnection: close\r\n\r\n';
      }
      socket.write(response);
    }
    if (!socket.destroyed) socket.destroy(err);
  };
  const onClose = (): void => {
    activeSockets.delete(socket);
    idleSockets.delete(socket);
    storedTimeouts?.delete(socket);
    if (currentReq && !currentReq.aborted && (!currentReq.complete || (currentRes && !currentRes.writableFinished))) {
      currentReq.aborted = true;
      currentReq.emit('aborted');
      if (currentReq.listenerCount('error') > 0) {
        currentReq.emit('error', createAbortedError());
      }
    }
    if (currentRes && !currentRes.writableFinished) {
      currentRes.emit('close');
    }
    currentReq = null;
    currentRes = null;
  };
  socket.on('data', onData);
  socket.on('end', onEnd);
  socket.on('error', onError);
  socket.on('close', onClose);

  // Node hands the socket back to the user when a `data` or `readable`
  // listener is added. Until then the parser owns the bytes.
  const parserHandle = {
    _consumed: true,
    unconsume(): void {
      socket.removeListener('data', onData);
    },
  };
  const httpSocket = socket as SocketInstance & {
    parser: typeof parserHandle | null;
  };
  httpSocket.parser = parserHandle;
  const originalOn = socket.on;
  const originalAdd = socket.addListener;
  const originalPrepend = socket.prependListener;
  const wrapListener = (original: typeof socket.on): typeof socket.on => {
    const wrapped = function listenerWrap(
      this: SocketInstance,
      event: string | symbol,
      listener: (...args: unknown[]) => void,
    ): SocketInstance {
      const result = original.call(this, event, listener);
      if (httpSocket.parser === null) {
        socket.on = originalOn;
        socket.addListener = originalAdd;
        socket.prependListener = originalPrepend;
        return result;
      }
      if (event === 'data' || event === 'readable') {
        if (parserHandle._consumed) parserHandle.unconsume();
        parserHandle._consumed = false;
      }
      return result;
    };
    return wrapped as typeof socket.on;
  };
  socket.on = wrapListener(originalOn);
  socket.addListener = wrapListener(originalAdd);
  socket.prependListener = wrapListener(originalPrepend);
  socket.on('close', () => {
    httpSocket.parser = null;
  });
}

function createServer(
  options?: HttpServerOptions | RequestListener,
  requestListener?: RequestListener,
): Server {
  return new Server(options, requestListener);
}

function request(
  url: string | URL | RequestOptions,
  options?: RequestOptions | ((res: IncomingMessage) => void),
  cb?: (res: IncomingMessage) => void,
): ClientRequest {
  return new ClientRequest(url, options, cb);
}

function get(
  url: string | URL | RequestOptions,
  options?: RequestOptions | ((res: IncomingMessage) => void),
  cb?: (res: IncomingMessage) => void,
): ClientRequest {
  const req = request(url, options, cb);
  req.end();
  return req;
}

function CallableServer(
  this: unknown,
  options?: HttpServerOptions | RequestListener,
  requestListener?: RequestListener,
): Server {
  // Node: `if (!(this instanceof Server)) return new Server(...)`.
  // `http.Server.call(this)` from `new testServer()` must initialize `this`.
  if (!(this instanceof CallableServer)) {
    return new Server(options, requestListener);
  }
  let opts: HttpServerOptions = {};
  if (options != null && typeof options === 'object') {
    opts = options;
  }
  net.Server.call(this, { allowHalfOpen: true, noDelay: opts.noDelay ?? true, highWaterMark: opts.highWaterMark });
  initHttpServer(this, options, requestListener);
  return this;
}
CallableServer.prototype = Server.prototype;

function CallableAgent(
  this: unknown,
  options?: AgentOptions,
): Agent {
  if (new.target) {
    return ReflectConstruct(Agent, [options], new.target) as Agent;
  }
  return new Agent(options);
}
CallableAgent.prototype = Agent.prototype;

const methods = METHODS;
const HTTPParser = HttpParser;
function freeParser(_parser: HttpParser): void {}
const parsers = {
  alloc(): HttpParser {
    throw new Error('HTTPParser alloc is not available');
  },
  free: freeParser,
};

const internalHttp = {
  kOutHeaders,
  kHighWaterMark,
  kConnectionsCheckingInterval,
  HTTPParser,
  methods,
  parsers,
  freeParser,
};

const http = {
  Agent: CallableAgent,
  ClientRequest,
  IncomingMessage,
  METHODS,
  OutgoingMessage,
  Server: CallableServer,
  ServerResponse,
  STATUS_CODES,
  createServer,
  get,
  globalAgent,
  isValidHeaderName,
  isValidHeaderValue,
  maxHeaderSize,
  request,
  validateHeaderName,
  validateHeaderValue,
  _checkIsHttpToken: checkIsHttpToken,
  _checkInvalidHeaderChar: checkInvalidHeaderChar,
};

export default http;
export {
  internalHttp as 'module.exports',
  CallableAgent as Agent,
  ClientRequest,
  IncomingMessage,
  METHODS,
  OutgoingMessage,
  CallableServer as Server,
  ServerResponse,
  STATUS_CODES,
  createServer,
  get,
  globalAgent,
  isValidHeaderName,
  isValidHeaderValue,
  maxHeaderSize,
  request,
  validateHeaderName,
  validateHeaderValue,
  checkIsHttpToken as _checkIsHttpToken,
  checkInvalidHeaderChar as _checkInvalidHeaderChar,
  _connectionListener,
  Agent as HttpAgentClass,
  HTTPParser,
  methods,
  parsers,
  freeParser,
  kOutHeaders,
  kHighWaterMark,
  kConnectionsCheckingInterval,
};
