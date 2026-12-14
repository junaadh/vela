// Ported from Node.js v26.12.1, lib/http.js and lib/_http_*.js (MIT: see crates/vela-node/LICENSE).

import { Buffer } from 'node:buffer';
import EventEmitter from 'node:events';
import net, { NetServerClass, type NetSocketClass } from 'node:net';
import { Readable, Writable } from 'node:stream';
import { URL } from 'node:url';
import type { AbortSignal } from 'node:internal/abort_controller';
import { AbortError, codes } from 'node:internal/errors';
import { addAbortListener } from 'node:internal/events/abort_listener';
import {
  validateBoolean,
  validateFunction,
  validateNumber,
  validateObject,
  validateString,
} from 'node:internal/validators';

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
  NumberIsNaN,
  NumberParseInt,
  ObjectAssign,
  ObjectCreate,
  ObjectKeys,
  RegExpPrototypeExec,
  SafeMap,
  SafeSet,
  String,
  StringPrototypeSlice,
  StringPrototypeSplit,
  StringPrototypeToLowerCase,
  StringPrototypeToUpperCase,
  StringPrototypeTrim,
  SymbolDispose,
} = primordials;

const {
  ERR_HTTP_HEADERS_SENT,
  ERR_HTTP_INVALID_HEADER_VALUE,
  ERR_HTTP_INVALID_STATUS_CODE,
  ERR_INVALID_ARG_TYPE,
  ERR_INVALID_ARG_VALUE,
  ERR_INVALID_CHAR,
  ERR_INVALID_HTTP_TOKEN,
  ERR_INVALID_PROTOCOL,
} = codes;

const METHODS: string[] = [
  'ACL', 'BIND', 'CHECKOUT', 'CONNECT', 'COPY', 'DELETE', 'GET', 'HEAD',
  'LINK', 'LOCK', 'M-SEARCH', 'MERGE', 'MKACTIVITY', 'MKCALENDAR', 'MKCOL',
  'MOVE', 'NOTIFY', 'OPTIONS', 'PATCH', 'POST', 'PRI', 'PROPFIND', 'PROPPATCH',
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

const maxHeaderSize = 16384;

const tokenRegExp = /^[\^_`a-zA-Z\-0-9!#$%&'*+.|~]+$/;
const headerCharRegExp = /[^\t\x20-\x7e\x80-\xff]/;

function checkIsHttpToken(val: string): boolean {
  return RegExpPrototypeExec(tokenRegExp, val) !== null;
}

function checkInvalidHeaderChar(val: string): boolean {
  return RegExpPrototypeExec(headerCharRegExp, val) !== null;
}

function validateHeaderName(name: string, label?: string): void {
  if (typeof name !== 'string' || !name || !checkIsHttpToken(name)) {
    throw new ERR_INVALID_HTTP_TOKEN(label || 'Header name', name);
  }
}

function validateHeaderValue(name: string, value: unknown): void {
  if (value === undefined) {
    throw new ERR_HTTP_INVALID_HEADER_VALUE(value, name);
  }
  if (ArrayIsArray(value)) {
    for (let i = 0; i < value.length; i++) {
      if (checkInvalidHeaderChar(String(value[i]))) {
        throw new ERR_INVALID_CHAR('header content', name);
      }
    }
  } else if (checkInvalidHeaderChar(String(value))) {
    throw new ERR_INVALID_CHAR('header content', name);
  }
}

type SocketInstance = NetSocketClass;

type HeaderValue = string | number | readonly string[];

function addHeaderLine(
  headers: Record<string, string | string[]>,
  headersDistinct: Record<string, string[]>,
  rawHeaders: string[],
  field: string,
  value: string,
): void {
  ArrayPrototypePush(rawHeaders, field, value);
  const key = StringPrototypeToLowerCase(field);

  if (headersDistinct[key] === undefined) {
    headersDistinct[key] = [value];
  } else {
    ArrayPrototypePush(headersDistinct[key], value);
  }

  if (key === 'set-cookie') {
    const existing = headers[key];
    if (ArrayIsArray(existing)) {
      ArrayPrototypePush(existing, value);
    } else {
      headers[key] = [value];
    }
  } else if (headers[key] === undefined) {
    headers[key] = value;
  } else if (
    key === 'content-type' ||
    key === 'content-length' ||
    key === 'user-agent' ||
    key === 'referer' ||
    key === 'host' ||
    key === 'authorization' ||
    key === 'proxy-authorization' ||
    key === 'if-modified-since' ||
    key === 'if-unmodified-since' ||
    key === 'from' ||
    key === 'location' ||
    key === 'max-forwards'
  ) {
    // Drop duplicate single-value headers per Node's _addHeaderLine.
  } else if (key === 'cookie') {
    headers[key] = `${headers[key]}; ${value}`;
  } else {
    headers[key] = `${headers[key]}, ${value}`;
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
  socket: SocketInstance | null;
  connection: SocketInstance | null;

  constructor(socket: SocketInstance | null = null) {
    super();
    this.socket = socket;
    this.connection = socket;
  }

  _read(): void {
    // Data is pushed by the HTTP parser attached to the socket.
  }

  setTimeout(msecs: number, callback?: () => void): this {
    if (callback) {
      this.on('timeout', callback);
    }
    this.socket?.setTimeout(msecs);
    return this;
  }

  _addHeaderLine(field: string, value: string): void {
    addHeaderLine(this.headers, this.headersDistinct, this.rawHeaders, field, value);
  }
}

class OutgoingMessage extends Writable {
  headersSent = false;
  sendDate = false;
  chunkedEncoding = false;
  useChunkedEncodingByDefault = true;
  shouldKeepAlive = true;
  socket: SocketInstance | null = null;
  connection: SocketInstance | null = null;
  _header: string | null = null;
  _hasBody = true;
  _headers: Map<string, [string, HeaderValue]> = new SafeMap();
  _trailers: [string, string][] = [];
  _contentLength: number | null = null;
  _implicitHeaderSent = false;

  constructor() {
    super({ autoDestroy: false });
  }

  setHeader(name: string, value: HeaderValue): this {
    if (this.headersSent) {
      throw new ERR_HTTP_HEADERS_SENT('set');
    }
    validateHeaderName(name);
    validateHeaderValue(name, value);
    const lower = StringPrototypeToLowerCase(name);
    this._headers.set(lower, [name, value]);
    return this;
  }

  appendHeader(name: string, value: HeaderValue): this {
    if (this.headersSent) {
      throw new ERR_HTTP_HEADERS_SENT('append');
    }
    validateHeaderName(name);
    validateHeaderValue(name, value);
    const lower = StringPrototypeToLowerCase(name);
    const existing = this._headers.get(lower);
    if (!existing) {
      this._headers.set(lower, [name, value]);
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
      this._headers.set(lower, [existing[0], next]);
    }
    return this;
  }

  getHeader(name: string): HeaderValue | undefined {
    validateString(name, 'name');
    const entry = this._headers.get(StringPrototypeToLowerCase(name));
    return entry ? entry[1] : undefined;
  }

  getHeaders(): Record<string, HeaderValue> {
    const out: Record<string, HeaderValue> = ObjectCreate(null);
    this._headers.forEach(([_, val], key) => {
      out[key] = val;
    });
    return out;
  }

  getHeaderNames(): string[] {
    const names: string[] = [];
    this._headers.forEach((_, key) => {
      ArrayPrototypePush(names, key);
    });
    return names;
  }

  getRawHeaderNames(): string[] {
    const names: string[] = [];
    this._headers.forEach(([raw]) => {
      ArrayPrototypePush(names, raw);
    });
    return names;
  }

  hasHeader(name: string): boolean {
    validateString(name, 'name');
    return this._headers.has(StringPrototypeToLowerCase(name));
  }

  removeHeader(name: string): void {
    if (this.headersSent) {
      throw new ERR_HTTP_HEADERS_SENT('remove');
    }
    validateString(name, 'name');
    this._headers.delete(StringPrototypeToLowerCase(name));
  }

  addTrailers(headers: Record<string, HeaderValue>): void {
    validateObject(headers, 'headers');
    const keys = ObjectKeys(headers);
    for (let i = 0; i < keys.length; i++) {
      const key = keys[i];
      validateHeaderName(key, 'Trailer name');
      const val = headers[key];
      validateHeaderValue(key, val);
      ArrayPrototypePush(this._trailers, [key, String(val)]);
    }
  }

  setTimeout(msecs: number, callback?: () => void): this {
    if (callback) {
      this.on('timeout', callback);
    }
    this.socket?.setTimeout(msecs);
    return this;
  }

  _buildHeaderBlock(firstLine: string): string {
    let head = `${firstLine}\r\n`;
    const hasDate = this._headers.has('date');
    const hasContentLength = this._headers.has('content-length');
    const hasTransferEncoding = this._headers.has('transfer-encoding');
    const hasConnection = this._headers.has('connection');

    if (hasContentLength) {
      const clVal = this._headers.get('content-length')![1];
      this._contentLength = Number(clVal);
      this.chunkedEncoding = false;
    } else if (hasTransferEncoding) {
      const teVal = StringPrototypeToLowerCase(String(this._headers.get('transfer-encoding')![1]));
      this.chunkedEncoding = teVal.includes('chunked');
    } else if (this.useChunkedEncodingByDefault && this._hasBody) {
      this.chunkedEncoding = true;
    }

    this._headers.forEach(([rawName, val]) => {
      if (ArrayIsArray(val)) {
        for (let i = 0; i < val.length; i++) {
          head += `${rawName}: ${val[i]}\r\n`;
        }
      } else {
        head += `${rawName}: ${val}\r\n`;
      }
    });

    if (this.sendDate && !hasDate) {
      head += `Date: ${DatePrototypeToUTCString(new Date())}\r\n`;
    }
    if (!hasConnection) {
      head += `Connection: ${this.shouldKeepAlive ? 'keep-alive' : 'close'}\r\n`;
    }
    if (!hasContentLength && !hasTransferEncoding && this.chunkedEncoding && this._hasBody) {
      head += 'Transfer-Encoding: chunked\r\n';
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
    if (this._header && this.socket) {
      const h = this._header;
      this._header = '';
      this.socket.write(h);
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
      if (this._header && this.socket && !this.socket.destroyed) {
        const h = this._header;
        this._header = '';
        return this.socket.write(h, callback);
      }
      if (callback) process.nextTick(callback);
      return true;
    }
    return this.write(str, encoding, callback);
  }

  _write(chunk: unknown, encoding: string, callback: (err?: Error | null) => void): void {
    if (!this.headersSent) {
      this._implicitHeader();
    }
    const buf = Buffer.isBuffer(chunk)
      ? chunk
      : Buffer.from(String(chunk), encoding);
    const sock = this.socket;
    if (!sock || sock.destroyed) {
      callback(null);
      return;
    }
    let prefix = '';
    if (this._header) {
      prefix = this._header;
      this._header = '';
    }
    if (!this._hasBody) {
      if (prefix) {
        sock.write(prefix, callback);
      } else {
        callback(null);
      }
      return;
    }
    if (this.chunkedEncoding) {
      if (buf.length === 0) {
        if (prefix) {
          sock.write(prefix, callback);
        } else {
          callback(null);
        }
        return;
      }
      const chunkHeader = `${prefix}${buf.length.toString(16)}\r\n`;
      const payload = Buffer.concat([Buffer.from(chunkHeader, 'latin1'), buf, Buffer.from('\r\n', 'latin1')]);
      sock.write(payload, callback);
    } else {
      const payload = prefix ? Buffer.concat([Buffer.from(prefix, 'latin1'), buf]) : buf;
      sock.write(payload, callback);
    }
  }

  _final(callback: (err?: Error | null) => void): void {
    if (!this.headersSent) {
      if (!this._headers.has('content-length') && !this._headers.has('transfer-encoding') && this._hasBody) {
        this._headers.set('content-length', ['Content-Length', 0]);
        this.useChunkedEncodingByDefault = false;
      }
      this._implicitHeader();
    }
    const sock = this.socket;
    if (!sock || sock.destroyed) {
      callback(null);
      return;
    }
    let out = '';
    if (this._header) {
      out += this._header;
      this._header = '';
    }
    if (this.chunkedEncoding && this._hasBody) {
      out += '0\r\n';
      for (let i = 0; i < this._trailers.length; i++) {
        out += `${this._trailers[i][0]}: ${this._trailers[i][1]}\r\n`;
      }
      out += '\r\n';
    }
    if (out.length > 0) {
      sock.write(out, (err?: Error | null) => {
        if (this instanceof ServerResponse && !this.shouldKeepAlive && sock && !sock.destroyed) {
          sock.end();
        }
        callback(err);
      });
    } else {
      if (this instanceof ServerResponse && !this.shouldKeepAlive && sock && !sock.destroyed) {
        sock.end();
      }
      callback(null);
    }
  }
}

class ServerResponse extends OutgoingMessage {
  statusCode = 200;
  statusMessage: string | undefined = undefined;
  req: IncomingMessage;

  constructor(req: IncomingMessage) {
    super();
    this.req = req;
    this.sendDate = true;
    if (req.method === 'HEAD') {
      this._hasBody = false;
    }
    const conn = StringPrototypeToLowerCase(String(req.headers.connection ?? ''));
    if (req.httpVersionMajor === 1 && req.httpVersionMinor === 0) {
      this.shouldKeepAlive = conn === 'keep-alive';
      this.useChunkedEncodingByDefault = false;
    } else {
      this.shouldKeepAlive = conn !== 'close';
    }
  }

  assignSocket(socket: SocketInstance): void {
    this.socket = socket;
    this.connection = socket;
  }

  detachSocket(socket: SocketInstance): void {
    if (this.socket === socket) {
      this.socket = null;
      this.connection = null;
    }
  }

  writeContinue(cb?: () => void): void {
    this.socket?.write('HTTP/1.1 100 Continue\r\n\r\n', cb);
  }

  writeProcessing(cb?: () => void): void {
    this.socket?.write('HTTP/1.1 102 Processing\r\n\r\n', cb);
  }

  writeEarlyHints(hints: Record<string, HeaderValue>, cb?: () => void): void {
    let head = 'HTTP/1.1 103 Early Hints\r\n';
    const keys = ObjectKeys(hints);
    for (let i = 0; i < keys.length; i++) {
      const k = keys[i];
      const v = hints[k];
      if (ArrayIsArray(v)) {
        for (let j = 0; j < v.length; j++) {
          head += `${k}: ${v[j]}\r\n`;
        }
      } else {
        head += `${k}: ${v}\r\n`;
      }
    }
    head += '\r\n';
    this.socket?.write(head, cb);
  }

  writeHead(
    statusCode: number,
    reason?: string | Record<string, HeaderValue> | readonly string[],
    obj?: Record<string, HeaderValue> | readonly string[],
  ): this {
    if (this.headersSent) {
      throw new ERR_HTTP_HEADERS_SENT('write');
    }
    const code = Number(statusCode);
    if (NumberIsNaN(code) || code < 100 || code > 999 || (code | 0) !== code) {
      throw new ERR_HTTP_INVALID_STATUS_CODE(statusCode);
    }

    let statusMessage: string;
    let headersArg: Record<string, HeaderValue> | readonly string[] | undefined;

    if (typeof reason === 'string') {
      statusMessage = reason;
      headersArg = obj;
    } else {
      statusMessage = this.statusMessage || STATUS_CODES[code] || 'unknown';
      headersArg = reason;
    }

    if (checkInvalidHeaderChar(statusMessage)) {
      throw new ERR_INVALID_CHAR('statusMessage', statusMessage);
    }

    this.statusCode = code;
    this.statusMessage = statusMessage;

    if (headersArg !== undefined) {
      if (ArrayIsArray(headersArg)) {
        for (let i = 0; i + 1 < headersArg.length; i += 2) {
          this.setHeader(String(headersArg[i]), String(headersArg[i + 1]));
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

    if (this.socket?.server && !this.socket.server.listening) {
      this.shouldKeepAlive = false;
    }

    if (code === 204 || code === 304 || (code >= 100 && code <= 199)) {
      this._hasBody = false;
      this.useChunkedEncodingByDefault = false;
      this.chunkedEncoding = false;
      if ((code === 204 || code === 304) && this._headers.has('transfer-encoding')) {
        this.shouldKeepAlive = false;
      }
    }

    this._header = this._buildHeaderBlock(`HTTP/1.1 ${code} ${statusMessage}`);
    this.headersSent = true;
    return this;
  }

  _implicitHeader(): void {
    this.writeHead(this.statusCode, this.statusMessage);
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

class HttpParser {
  #mode: 'request' | 'response';
  #buf: Buffer = Buffer.alloc(0);
  #state: 'head' | 'body_cl' | 'body_chunk_size' | 'body_chunk_data' | 'body_chunk_crlf' | 'body_eof' = 'head';
  #remaining = 0;
  #currentMsg: IncomingMessage | null = null;
  #socket: SocketInstance;
  #onHeadersComplete: (msg: IncomingMessage) => void;
  #onMessageComplete: (msg: IncomingMessage) => void;
  #onError: (err: Error) => void;
  #expectNoBody: () => boolean;

  constructor(
    mode: 'request' | 'response',
    socket: SocketInstance,
    onHeadersComplete: (msg: IncomingMessage) => void,
    onMessageComplete: (msg: IncomingMessage) => void,
    onError: (err: Error) => void,
    expectNoBody: () => boolean = () => false,
  ) {
    this.#mode = mode;
    this.#socket = socket;
    this.#onHeadersComplete = onHeadersComplete;
    this.#onMessageComplete = onMessageComplete;
    this.#onError = onError;
    this.#expectNoBody = expectNoBody;
  }

  feed(chunk: Buffer): void {
    this.#buf = this.#buf.length === 0 ? chunk : Buffer.concat([this.#buf, chunk]);

    while (true) {
      if (this.#state === 'head') {
        const endIdx = findHeaderEnd(this.#buf);
        if (endIdx < 0) {
          // Validate the first line eagerly if a CRLF has arrived, so malformed
          // trailing data (like `\r\nhello world`) fails immediately instead of hanging.
          const firstCrlf = findCRLF(this.#buf);
          if (firstCrlf === 0) {
            this.#onError(new Error('Parse Error: Expected HTTP/'));
            return;
          }
          if (firstCrlf > 0) {
            const firstLine = this.#buf.subarray(0, firstCrlf).toString('latin1');
            if (this.#mode === 'request') {
              const parts = StringPrototypeSplit(firstLine, ' ');
              if (parts.length < 3 || !parts[2].startsWith('HTTP/') || !checkIsHttpToken(parts[0])) {
                this.#onError(new Error('Parse Error: Invalid request line'));
                return;
              }
            } else if (!firstLine.startsWith('HTTP/')) {
              this.#onError(new Error('Parse Error: Invalid status line'));
              return;
            }
          }
          if (this.#buf.length > maxHeaderSize) {
            this.#onError(new Error('Parse Error: Header overflow'));
          }
          return;
        }
        const headRaw = this.#buf.subarray(0, endIdx).toString('latin1');
        this.#buf = this.#buf.subarray(endIdx + 4);
        const parsed = parseHeadBlock(headRaw);
        if (!parsed) {
          this.#onError(new Error('Parse Error'));
          return;
        }
        const msg = new IncomingMessage(this.#socket);
        if (this.#mode === 'request') {
          const parts = StringPrototypeSplit(parsed.firstLine, ' ');
          if (parts.length < 3 || !parts[2].startsWith('HTTP/')) {
            this.#onError(new Error('Parse Error: Invalid request line'));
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
          if (firstSpace < 0 || !parsed.firstLine.startsWith('HTTP/')) {
            this.#onError(new Error('Parse Error: Invalid status line'));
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

        for (let i = 0; i < parsed.headers.length; i++) {
          msg._addHeaderLine(parsed.headers[i][0], parsed.headers[i][1]);
        }

        this.#currentMsg = msg;
        this.#onHeadersComplete(msg);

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
            this.#onError(new Error('Parse Error: Invalid Content-Length'));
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
            this.#currentMsg.push(data);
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
        this.#currentMsg?.push(slice);
        if (this.#remaining === 0) {
          this.#finishMessage();
          continue;
        }
        return;
      }

      if (this.#state === 'body_chunk_size') {
        const crlfIdx = findCRLF(this.#buf);
        if (crlfIdx < 0) return;
        const sizeLine = this.#buf.subarray(0, crlfIdx).toString('latin1');
        this.#buf = this.#buf.subarray(crlfIdx + 2);
        const semi = sizeLine.indexOf(';');
        const hex = StringPrototypeTrim(semi >= 0 ? StringPrototypeSlice(sizeLine, 0, semi) : sizeLine);
        const size = NumberParseInt(hex, 16);
        if (NumberIsNaN(size) || size < 0) {
          this.#onError(new Error('Parse Error: Invalid chunk size'));
          return;
        }
        if (size === 0) {
          // Consume trailing CRLF (or trailers ending with CRLFCRLF).
          const endTrailer = findCRLF(this.#buf);
          if (endTrailer === 0) {
            this.#buf = this.#buf.subarray(2);
          } else if (endTrailer > 0) {
            const dbl = findHeaderEnd(this.#buf);
            if (dbl >= 0) {
              const trailerRaw = this.#buf.subarray(0, dbl).toString('latin1');
              this.#buf = this.#buf.subarray(dbl + 4);
              const trailerLines = StringPrototypeSplit(trailerRaw, '\r\n');
              for (let i = 0; i < trailerLines.length; i++) {
                const colon = trailerLines[i].indexOf(':');
                if (colon > 0 && this.#currentMsg) {
                  const k = StringPrototypeSlice(trailerLines[i], 0, colon);
                  const v = StringPrototypeTrim(StringPrototypeSlice(trailerLines[i], colon + 1));
                  ArrayPrototypePush(this.#currentMsg.rawTrailers, k, v);
                  this.#currentMsg.trailers[StringPrototypeToLowerCase(k)] = v;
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
        this.#currentMsg?.push(slice);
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
          this.#currentMsg?.push(data);
        }
        return;
      }
    }
  }

  eof(): void {
    if (this.#state === 'body_eof' && this.#currentMsg) {
      this.#finishMessage();
    } else if (this.#currentMsg && !this.#currentMsg.complete) {
      this.#currentMsg.aborted = true;
      this.#currentMsg.emit('aborted');
      this.#currentMsg.push(null);
      this.#currentMsg = null;
    }
  }

  #finishMessage(): void {
    const msg = this.#currentMsg;
    this.#currentMsg = null;
    this.#state = 'head';
    this.#remaining = 0;
    if (msg) {
      msg.complete = true;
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
}

interface QueuedRequest {
  req: ClientRequest;
  options: Record<string, unknown>;
}

function createAbortedError(): Error & { code?: string } {
  const err = new Error('aborted') as Error & { code?: string };
  err.code = 'ECONNRESET';
  return err;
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
    this.scheduling = opts.scheduling ?? 'lifo';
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
      const socket = this.createConnection(next.options);
      next.req._attachSocket(socket, this, name, next.options);
    }
  }

  createConnection(options: Record<string, unknown>): SocketInstance {
    const socket = net.createConnection(options);
    const name = this.getName(options);
    if (!this.sockets[name]) {
      this.sockets[name] = [];
    }
    ArrayPrototypePush(this.sockets[name], socket);
    this.#trackedSockets.add(socket);
    this.totalSocketCount++;
    socket.once('close', () => {
      this.#removeFromList(this.sockets, name, socket);
      this.#removeFromList(this.freeSockets, name, socket);
      if (this.#trackedSockets.delete(socket)) {
        this.totalSocketCount = Math.max(0, this.totalSocketCount - 1);
      }
      this.#pumpQueue(name);
    });
    return socket;
  }

  addRequest(req: ClientRequest, options: Record<string, unknown>): void {
    const name = this.getName(options);
    const freeList = this.freeSockets[name];
    if (freeList && freeList.length > 0) {
      while (freeList.length > 0) {
        const socket = this.scheduling === 'fifo' ? freeList.shift()! : freeList.pop()!;
        if (freeList.length === 0) {
          delete this.freeSockets[name];
        }
        if (!socket.destroyed && socket.writable) {
          socket.removeListener('error', freeSocketErrorListener);
          if (!this.sockets[name]) {
            this.sockets[name] = [];
          }
          ArrayPrototypePush(this.sockets[name], socket);
          req.reusedSocket = true;
          req._attachSocket(socket, this, name, options);
          return;
        }
      }
    }

    const active = this.sockets[name]?.length ?? 0;
    if (active < this.maxSockets && this.totalSocketCount < this.maxTotalSockets) {
      const socket = this.createConnection(options);
      req._attachSocket(socket, this, name, options);
      return;
    }

    if (!this.requests[name]) {
      this.requests[name] = [];
    }
    ArrayPrototypePush(this.requests[name], { req, options });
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
    this.#removeFromList(this.sockets, name, socket);
    if (socket.destroyed || !socket.writable) {
      this.#pumpQueue(name);
      return;
    }
    const q = this.requests[name];
    if (q && q.length > 0) {
      while (q.length > 0) {
        const next = q.shift()!;
        if (q.length === 0) {
          delete this.requests[name];
        }
        if (next.req.destroyed) continue;
        if (keepAlive) {
          if (!this.sockets[name]) {
            this.sockets[name] = [];
          }
          ArrayPrototypePush(this.sockets[name], socket);
          next.req.reusedSocket = true;
          next.req._attachSocket(socket, this, name, next.options);
          return;
        }
        socket.destroy();
        this.addRequest(next.req, next.options);
        return;
      }
    }
    if (keepAlive && this.keepAlive && (this.freeSockets[name]?.length ?? 0) < this.maxFreeSockets) {
      if (!this.freeSockets[name]) {
        this.freeSockets[name] = [];
      }
      ArrayPrototypePush(this.freeSockets[name], socket);
      socket.on('error', freeSocketErrorListener);
      socket.emit('free');
      return;
    }
    socket.destroy();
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

const globalAgent = new Agent({ keepAlive: false });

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
  agent?: Agent | boolean;
  socketPath?: string;
  timeout?: number;
  signal?: AbortSignal;
  createConnection?: (options: Record<string, unknown>) => SocketInstance;
}

class ClientRequest extends OutgoingMessage {
  method: string;
  path: string;
  host: string;
  protocol: string;
  reusedSocket = false;
  res: IncomingMessage | null = null;
  aborted = false;

  #parser: HttpParser | null = null;
  #abortListener: { [Symbol.dispose](): void } | undefined;
  #agent: Agent | null = null;
  #agentName = '';
  #queuedOps: Array<() => void> = [];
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

    if (typeof input === 'string') {
      const parsed = new URL(input);
      const base: RequestOptions = {
        protocol: parsed.protocol,
        hostname: parsed.hostname.startsWith('[') ? parsed.hostname.slice(1, -1) : parsed.hostname,
        port: parsed.port ? Number(parsed.port) : undefined,
        path: `${parsed.pathname}${parsed.search}`,
      };
      if (typeof options === 'function') {
        opts = base;
        callback = options;
      } else {
        opts = ObjectAssign(base, options);
      }
    } else if (input instanceof URL) {
      const base: RequestOptions = {
        protocol: input.protocol,
        hostname: input.hostname.startsWith('[') ? input.hostname.slice(1, -1) : input.hostname,
        port: input.port ? Number(input.port) : undefined,
        path: `${input.pathname}${input.search}`,
      };
      if (typeof options === 'function') {
        opts = base;
        callback = options;
      } else {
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

    const method = opts.method ? StringPrototypeToUpperCase(opts.method) : 'GET';
    if (!checkIsHttpToken(method)) {
      throw new ERR_INVALID_HTTP_TOKEN('Method', method);
    }

    const path = opts.path || '/';
    if (checkInvalidHeaderChar(path)) {
      throw new ERR_INVALID_CHAR('request path', path);
    }

    this.protocol = protocol;
    this.method = method;
    this.path = path;
    const host = opts.hostname || opts.host || 'localhost';
    const defaultPort = opts.defaultPort ?? 80;
    const port = opts.port !== undefined && opts.port !== null && opts.port !== ''
      ? Number(opts.port)
      : defaultPort;
    this.host = host;
    const activeAgent: Agent | null = opts.agent === false
      ? null
      : (opts.agent && typeof opts.agent === 'object' ? opts.agent : globalAgent);
    this.shouldKeepAlive = Boolean(
      activeAgent && (activeAgent.keepAlive || activeAgent.maxSockets < Infinity),
    );

    if (method === 'GET' || method === 'HEAD' || method === 'DELETE' || method === 'OPTIONS' || method === 'TRACE') {
      this.useChunkedEncodingByDefault = false;
      this._hasBody = false;
    }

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
            if (lower === 'cookie' && this._headers.has(lower)) {
              const prev = this._headers.get(lower)![1];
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
            this.setHeader(k, val);
          }
        }
      }
    }

    if (!headersIsArray && !this._headers.has('host')) {
      const hostHeader = port === defaultPort ? host : `${host}:${port}`;
      this._headers.set('host', ['Host', hostHeader]);
    }

    if (!headersIsArray && opts.auth && !this._headers.has('authorization')) {
      const encoded = Buffer.from(opts.auth).toString('base64');
      this._headers.set('authorization', ['Authorization', `Basic ${encoded}`]);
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

    const connectOpts: Record<string, unknown> = opts.socketPath
      ? { path: opts.socketPath }
      : { host, port };
    if (opts.timeout !== undefined) {
      connectOpts.timeout = opts.timeout;
    }

    if (typeof opts.createConnection === 'function') {
      const socket = opts.createConnection(connectOpts);
      this._attachSocket(socket, null, '', connectOpts);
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
    this.#agent = agent;
    this.#agentName = agentName;

    this.#parser = new HttpParser(
      'response',
      socket,
      (res) => {
        this.res = res;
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
        this.emit('response', res);
      },
      (res) => {
        this.#abortListener?.[Symbol.dispose]();
        this.#abortListener = undefined;
        const connHdr = StringPrototypeToLowerCase(String(res.headers.connection ?? ''));
        const resKeepAlive = res.httpVersionMajor === 1 && res.httpVersionMinor === 0
          ? connHdr === 'keep-alive'
          : connHdr !== 'close';
        const keepAlive = this.shouldKeepAlive && resKeepAlive && !socket.destroyed;
        const release = (): void => {
          this.#detachSocketListeners();
          const ag = this.#agent;
          const name = this.#agentName;
          this.#agent = null;
          if (ag) {
            ag._releaseSocket(socket, name, keepAlive);
          } else if (!keepAlive && !socket.destroyed) {
            socket.destroy();
          }
        };
        process.nextTick(release);
      },
      (err) => {
        this.destroy(err);
      },
      () => this.method === 'HEAD',
    );

    const onData = (chunk: Buffer): void => {
      this.#parser?.feed(chunk);
    };
    const onEnd = (): void => {
      this.#parser?.eof();
    };
    const onError = (err: Error): void => {
      this.destroy(err);
    };
    const onTimeout = (): void => {
      this.emit('timeout');
    };
    const onClose = (): void => {
      this.#abortListener?.[Symbol.dispose]();
      this.#abortListener = undefined;
      this.#detachSocketListeners();
      if (this.res && !this.res.complete && !this.res.aborted) {
        this.res.aborted = true;
        this.res.emit('aborted');
        if (this.res.listenerCount('error') > 0) {
          this.res.emit('error', createAbortedError());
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
    socket.on('timeout', onTimeout);
    socket.on('close', onClose);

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

  setSocketKeepAlive(enable?: boolean, initialDelay?: number): void {
    this.socket?.setKeepAlive(enable, initialDelay);
  }

  abort(): void {
    if (this.aborted) return;
    this.aborted = true;
    if (this.res && !this.res.complete && !this.res.aborted) {
      this.res.aborted = true;
      this.res.emit('aborted');
      if (this.res.listenerCount('error') > 0) {
        this.res.emit('error', createAbortedError());
      }
    }
    this.destroy();
    this.emit('abort');
  }

  _destroy(err: Error | null, callback: (err?: Error | null) => void): void {
    this.#abortListener?.[Symbol.dispose]();
    this.#abortListener = undefined;
    this.#detachSocketListeners();
    this.#queuedOps = [];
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
  headersTimeout?: number;
  requestTimeout?: number;
  maxHeaderSize?: number;
  noDelay?: boolean;
}

type RequestListener = (req: IncomingMessage, res: ServerResponse) => void;

class Server extends NetServerClass {
  timeout = 0;
  keepAliveTimeout = 5000;
  headersTimeout = 60000;
  requestTimeout = 300000;
  maxHeadersCount: number | null = null;
  maxRequestsPerSocket = 0;
  #activeSockets: Set<SocketInstance> = new SafeSet();
  #idleSockets: Set<SocketInstance> = new SafeSet();

  constructor(options?: HttpServerOptions | RequestListener, requestListener?: RequestListener) {
    let opts: HttpServerOptions = {};
    let listener = requestListener;
    if (typeof options === 'function') {
      listener = options;
    } else if (options != null && typeof options === 'object') {
      opts = options;
    }
    super({ allowHalfOpen: true, noDelay: opts.noDelay ?? true });

    if (opts.keepAliveTimeout !== undefined) {
      validateNumber(opts.keepAliveTimeout, 'options.keepAliveTimeout');
      this.keepAliveTimeout = opts.keepAliveTimeout;
    }
    if (opts.headersTimeout !== undefined) {
      validateNumber(opts.headersTimeout, 'options.headersTimeout');
      this.headersTimeout = opts.headersTimeout;
    }
    if (opts.requestTimeout !== undefined) {
      validateNumber(opts.requestTimeout, 'options.requestTimeout');
      this.requestTimeout = opts.requestTimeout;
    }

    if (typeof listener === 'function') {
      this.on('request', listener);
    }

    this.on('connection', (socket: SocketInstance) => {
      this.#handleConnection(socket);
    });
  }

  #handleConnection(socket: SocketInstance): void {
    this.#activeSockets.add(socket);
    this.#idleSockets.add(socket);

    let currentReq: IncomingMessage | null = null;
    let currentRes: ServerResponse | null = null;

    const parser = new HttpParser(
      'request',
      socket,
      (req) => {
        this.#idleSockets.delete(socket);
        const res = new ServerResponse(req);
        res.assignSocket(socket);
        currentReq = req;
        currentRes = res;

        res.on('finish', () => {
          currentReq = null;
          currentRes = null;
          this.#idleSockets.add(socket);
          if ((!res.shouldKeepAlive || !this.listening) && !socket.destroyed) {
            socket.end();
          }
        });

        const expect = StringPrototypeToLowerCase(String(req.headers.expect ?? ''));
        if (expect === '100-continue') {
          if (this.listenerCount('checkContinue') > 0) {
            this.emit('checkContinue', req, res);
            return;
          }
          res.writeContinue();
        }
        this.emit('request', req, res);
      },
      () => {},
      (err) => {
        if (this.listenerCount('clientError') > 0) {
          this.emit('clientError', err, socket);
        } else if (!socket.destroyed) {
          socket.end('HTTP/1.1 400 Bad Request\r\nConnection: close\r\n\r\n');
        }
      },
    );

    socket.on('data', (chunk: Buffer) => {
      parser.feed(chunk);
    });
    socket.on('end', () => {
      parser.eof();
      if (currentReq && currentRes && !currentRes.writableEnded) {
        if (!currentReq.aborted) {
          currentReq.aborted = true;
          currentReq.emit('aborted');
          if (currentReq.listenerCount('error') > 0) {
            currentReq.emit('error', createAbortedError());
          }
        }
        if (!socket.destroyed) {
          socket.destroy();
        }
      } else if (!currentRes && !socket.destroyed) {
        socket.end();
      }
    });
    socket.on('error', () => {
      this.#activeSockets.delete(socket);
      this.#idleSockets.delete(socket);
    });
    socket.on('close', () => {
      this.#activeSockets.delete(socket);
      this.#idleSockets.delete(socket);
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
    });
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
    this.#activeSockets.forEach((sock) => {
      sock.destroy();
    });
    this.#activeSockets.clear();
    this.#idleSockets.clear();
  }

  closeIdleConnections(): void {
    this.#idleSockets.forEach((sock) => {
      sock.destroy();
    });
    this.#idleSockets.clear();
  }

  close(cb?: (err?: Error) => void): this {
    super.close(cb);
    this.closeIdleConnections();
    return this;
  }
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
  return new Server(options, requestListener);
}
CallableServer.prototype = Server.prototype;

const http = {
  Agent,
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
  maxHeaderSize,
  request,
  validateHeaderName,
  validateHeaderValue,
};

export default http;
export {
  http as 'module.exports',
  Agent,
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
  maxHeaderSize,
  request,
  validateHeaderName,
  validateHeaderValue,
};
