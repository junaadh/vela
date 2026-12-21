// Node's `internalBinding('http_parser')` parser. The C++ binding is llhttp
// (`src/node_http_parser.cc`); this is the same JavaScript surface: `initialize`,
// `execute`, `finish`, and the callback slots `kOnHeaders` and the rest.
// `execute` reads `offset` and `length` when they are given. Node 26's binding
// parses the whole view and ignores them; the suite tests pass either way,
// and honoring the slice is what a later pipelined read needs.

import { Buffer } from 'node:buffer';
import { getOptionValue } from 'node:internal/options';

const {
  ArrayPrototypeIndexOf,
  ArrayPrototypePush,
  Error,
  Number,
  NumberIsFinite,
  StringPrototypeSlice,
  StringPrototypeSplit,
  StringPrototypeToLowerCase,
  StringPrototypeTrim,
  TypeError,
  Uint8Array,
} = primordials;

const REQUEST = 1;
const RESPONSE = 2;
const kOnMessageBegin = 0;
const kOnHeaders = 1;
const kOnHeadersComplete = 2;
const kOnBody = 3;
const kOnMessageComplete = 4;
const kOnExecute = 5;
const kOnTimeout = 6;
const kMaxHeaderFieldsCount = 32;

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

type ParseFail = Error & { code: string; reason: string; bytesParsed: number };

type Callback = ((...args: unknown[]) => unknown) | null | undefined;

function parseError(code: string, reason: string, bytesParsed: number, eof: boolean): ParseFail {
  const err = new Error(eof || reason.length === 0 ? 'Parse Error' : `Parse Error: ${reason}`) as ParseFail;
  err.code = code;
  err.reason = reason;
  err.bytesParsed = bytesParsed;
  return err;
}

function methodIndex(name: string): number {
  return ArrayPrototypeIndexOf(allMethods, name);
}

function isTokenChar(code: number): boolean {
  if (code >= 0x30 && code <= 0x39) return true;
  if (code >= 0x41 && code <= 0x5a) return true;
  if (code >= 0x61 && code <= 0x7a) return true;
  return code === 0x21 || code === 0x23 || code === 0x24 || code === 0x25 ||
    code === 0x26 || code === 0x27 || code === 0x2a || code === 0x2b ||
    code === 0x2d || code === 0x2e || code === 0x5e || code === 0x5f ||
    code === 0x60 || code === 0x7c || code === 0x7e;
}

function headerNameOk(name: string): boolean {
  if (name.length === 0) return false;
  for (let i = 0; i < name.length; i++) {
    if (!isTokenChar(name.charCodeAt(i))) return false;
  }
  return true;
}

function latin1(bytes: Uint8Array, start: number, end: number): string {
  let out = '';
  for (let i = start; i < end; i++) out += String.fromCharCode(bytes[i]);
  return out;
}

function findCrlf(bytes: Uint8Array, from: number): number {
  for (let i = from; i + 1 < bytes.length; i++) {
    if (bytes[i] === 0x0d && bytes[i + 1] === 0x0a) return i;
  }
  return -1;
}

function copyBytes(src: Uint8Array, start: number, end: number): Uint8Array {
  const out = new Uint8Array(end - start);
  for (let i = start; i < end; i++) out[i - start] = src[i];
  return out;
}

function concatBytes(a: Uint8Array, b: Uint8Array): Uint8Array {
  if (a.length === 0) return b;
  if (b.length === 0) return a;
  const out = new Uint8Array(a.length + b.length);
  out.set(a, 0);
  out.set(b, a.length);
  return out;
}

type ConsumableSocket = {
  on(event: string, listener: (chunk: unknown) => void): unknown;
  removeListener(event: string, listener: (chunk: unknown) => void): unknown;
};

function socketFromHandle(handle: unknown): ConsumableSocket | null {
  if (handle === null || typeof handle !== 'object') return null;
  const owner = (handle as { owner?: unknown }).owner;
  if (owner === null || typeof owner !== 'object') return null;
  const socket = owner as ConsumableSocket;
  if (typeof socket.on !== 'function' || typeof socket.removeListener !== 'function') return null;
  return socket;
}

function bytesOfChunk(chunk: unknown): Uint8Array {
  if (chunk instanceof Uint8Array) return chunk;
  if (typeof chunk === 'string') {
    const out = new Uint8Array(chunk.length);
    for (let i = 0; i < chunk.length; i++) out[i] = chunk.charCodeAt(i) & 0xff;
    return out;
  }
  if (chunk instanceof ArrayBuffer) return new Uint8Array(chunk);
  throw new TypeError('argument should be a Buffer or Uint8Array');
}

function viewOf(buffer: unknown, offset: unknown, length: unknown): Uint8Array {
  if (buffer instanceof Uint8Array) {
    const start = typeof offset === 'number' && NumberIsFinite(offset) ? offset : 0;
    const len = typeof length === 'number' && NumberIsFinite(length) ? length : buffer.byteLength - start;
    return buffer.subarray(start, start + len);
  }
  if (buffer instanceof ArrayBuffer) {
    return new Uint8Array(buffer);
  }
  throw new TypeError('argument should be a Buffer or Uint8Array');
}

class HTTPParser {
  static REQUEST = REQUEST;
  static RESPONSE = RESPONSE;
  static kOnMessageBegin = kOnMessageBegin;
  static kOnHeaders = kOnHeaders;
  static kOnHeadersComplete = kOnHeadersComplete;
  static kOnBody = kOnBody;
  static kOnMessageComplete = kOnMessageComplete;
  static kOnExecute = kOnExecute;
  static kOnTimeout = kOnTimeout;
  static kLenientNone = 0;
  static kLenientHeaders = 1 << 0;
  static kLenientChunkedLength = 1 << 1;
  static kLenientKeepAlive = 1 << 2;
  static kLenientTransferEncoding = 1 << 3;
  static kLenientVersion = 1 << 4;
  static kLenientDataAfterClose = 1 << 5;
  static kLenientOptionalLFAfterCR = 1 << 6;
  static kLenientOptionalCRLFAfterChunk = 1 << 7;
  static kLenientOptionalCRBeforeLF = 1 << 8;
  static kLenientSpacesAfterChunkSize = 1 << 9;
  static kLenientHeaderValueRelaxed = 1 << 10;
  static kLenientAll =
    (1 << 0) | (1 << 1) | (1 << 2) | (1 << 3) | (1 << 4) |
    (1 << 5) | (1 << 6) | (1 << 7) | (1 << 8) | (1 << 9);

  [kOnMessageBegin]: Callback = null;
  [kOnHeaders]: Callback = null;
  [kOnHeadersComplete]: Callback = null;
  [kOnBody]: Callback = null;
  [kOnMessageComplete]: Callback = null;
  [kOnExecute]: Callback = null;
  [kOnTimeout]: Callback = null;
  maxHeaderPairs: number | undefined;

  #type = 0;
  #maxHeaderSize = 16384;
  #pending: Uint8Array = new Uint8Array(0);
  #fields: string[] = [];
  #values: string[] = [];
  #url = '';
  #statusMessage = '';
  #method = 0;
  #statusCode = 0;
  #major = 1;
  #minor = 1;
  #flushed = false;
  #headerBytes = 0;
  #headerPairs = 0;
  #maxHeaderPairs = -1;
  #headersDone = false;
  #bodyMode: 'none' | 'cl' | 'chunk_size' | 'chunk_data' | 'chunk_crlf' | 'trailers' | 'eof' = 'none';
  #remaining = 0;
  #chunkLeft = 0;
  #upgrade = false;
  #connectionClose = false;
  #connectionKeepAlive = false;
  #transferEncoding = '';
  #contentLength: string | undefined;
  #initialized = false;
  #closed = false;
  #consumed: ConsumableSocket | null = null;
  #onConsumedData: ((chunk: unknown) => void) | null = null;

  initialize(type: number, _resource: object, maxHeaderSize?: number, _lenient?: number): void {
    this.#type = type === RESPONSE ? RESPONSE : REQUEST;
    const configured = typeof maxHeaderSize === 'number' && maxHeaderSize > 0
      ? maxHeaderSize
      : Number(getOptionValue('--max-http-header-size'));
    this.#maxHeaderSize = configured > 0 ? configured : 16384;
    this.#resetMessage();
    this.#pending = new Uint8Array(0);
    this.#initialized = true;
    this.#closed = false;
  }

  execute(buffer: unknown, offset?: unknown, length?: unknown): number | ParseFail {
    if (!(this instanceof HTTPParser) || !this.#initialized || this.#closed) {
      throw new TypeError('Illegal invocation');
    }
    const view = viewOf(buffer, offset, length);
    this.#pending = concatBytes(this.#pending, view);
    try {
      this.#parse();
    } catch (err) {
      if (err instanceof Error && (err as ParseFail).code !== undefined && (err as ParseFail).bytesParsed !== undefined) {
        return err as ParseFail;
      }
      throw err;
    }
    // The whole view is taken into the parser. Unparsed bytes stay pending
    // for the next call, and the return value is the view length.
    return view.length;
  }

  finish(): ParseFail | undefined {
    if (!(this instanceof HTTPParser) || !this.#initialized || this.#closed) {
      throw new TypeError('Illegal invocation');
    }
    if (this.#bodyMode === 'eof') {
      this.#emitBody(this.#pending);
      this.#pending = new Uint8Array(0);
      this.#completeMessage();
      return undefined;
    }
    if (!this.#headersDone && this.#pending.length === 0 && this.#bodyMode === 'none') {
      return undefined;
    }
    return parseError('HPE_INVALID_EOF_STATE', 'Invalid EOF state', 0, true);
  }

  close(): void {
    this.#closed = true;
    this.#pending = new Uint8Array(0);
  }

  free(): void {
    this.unconsume();
    this[kOnHeadersComplete] = null;
    this[kOnBody] = null;
    this[kOnMessageComplete] = null;
    this.close();
  }

  remove(): void {}

  pause(): void {}

  resume(): void {}

  consume(handle: unknown): void {
    const socket = socketFromHandle(handle);
    if (socket === null) return;
    this.unconsume();
    this.#consumed = socket;
    const parser = this;
    this.#onConsumedData = (chunk: unknown): void => {
      const bytes = bytesOfChunk(chunk);
      const ret = parser.execute(bytes);
      const cb = parser[kOnExecute];
      if (typeof cb === 'function') cb.call(parser, ret);
    };
    socket.on('data', this.#onConsumedData);
  }

  unconsume(): void {
    if (this.#consumed !== null && this.#onConsumedData !== null) {
      this.#consumed.removeListener('data', this.#onConsumedData);
    }
    this.#consumed = null;
    this.#onConsumedData = null;
  }

  getCurrentBuffer(): Buffer {
    return Buffer.from(this.#pending);
  }

  #resetMessage(): void {
    this.#fields = [];
    this.#values = [];
    this.#url = '';
    this.#statusMessage = '';
    this.#method = 0;
    this.#statusCode = 0;
    this.#major = 1;
    this.#minor = 1;
    this.#flushed = false;
    this.#headerBytes = 0;
    this.#headerPairs = 0;
    this.#maxHeaderPairs = -1;
    this.#headersDone = false;
    this.#bodyMode = 'none';
    this.#remaining = 0;
    this.#chunkLeft = 0;
    this.#upgrade = false;
    this.#connectionClose = false;
    this.#connectionKeepAlive = false;
    this.#transferEncoding = '';
    this.#contentLength = undefined;
  }

  #fail(code: string, reason: string, bytesParsed: number): never {
    throw parseError(code, reason, bytesParsed, false);
  }

  #callback(slot: number): Callback {
    const value = slot === kOnHeaders ? this[kOnHeaders]
      : slot === kOnHeadersComplete ? this[kOnHeadersComplete]
      : slot === kOnBody ? this[kOnBody]
      : slot === kOnMessageComplete ? this[kOnMessageComplete]
      : slot === kOnMessageBegin ? this[kOnMessageBegin]
      : null;
    return typeof value === 'function' ? value : null;
  }

  #parse(): void {
    while (this.#pending.length > 0) {
      if (!this.#headersDone) {
        if (!this.#readHead()) return;
        continue;
      }
      if (this.#bodyMode === 'cl') {
        if (!this.#readContentLength()) return;
        continue;
      }
      if (this.#bodyMode === 'chunk_size') {
        if (!this.#readChunkSize()) return;
        continue;
      }
      if (this.#bodyMode === 'chunk_data') {
        if (!this.#readChunkData()) return;
        continue;
      }
      if (this.#bodyMode === 'chunk_crlf') {
        if (!this.#readChunkCrlf()) return;
        continue;
      }
      if (this.#bodyMode === 'trailers') {
        if (!this.#readTrailers()) return;
        continue;
      }
      if (this.#bodyMode === 'eof') {
        this.#emitBody(this.#pending);
        this.#pending = new Uint8Array(0);
        return;
      }
      // `#completeMessage` clears the header flag. Leftover bytes are the next message.
      this.#resetMessage();
    }
  }

  #readHead(): boolean {
    // A pipelined message starts here. Pair limits are cached per header block,
    // so the previous message's count must not carry over.
    this.#headerBytes = 0;
    this.#headerPairs = 0;
    this.#maxHeaderPairs = -1;
    this.#fields = [];
    this.#values = [];
    this.#url = '';
    this.#flushed = false;
    this.#transferEncoding = '';
    this.#contentLength = undefined;
    this.#connectionClose = false;
    this.#connectionKeepAlive = false;
    this.#upgrade = false;
    const end = this.#headerEnd();
    if (end < 0) {
      if (this.#pending.length > this.#maxHeaderSize) {
        this.#fail('HPE_HEADER_OVERFLOW', 'Header overflow', 0);
      }
      return false;
    }
    const head = latin1(this.#pending, 0, end);
    this.#pending = this.#pending.subarray(end + 4);
    const lines = StringPrototypeSplit(head, '\r\n');
    const first = lines[0] ?? '';
    if (this.#type === REQUEST) this.#parseRequestLine(first);
    else this.#parseStatusLine(first);
    for (let i = 1; i < lines.length; i++) {
      const line = lines[i];
      if (line.length === 0) continue;
      this.#addHeaderLine(line);
    }
    this.#headersDone = true;
    this.#finishHeaders();
    return true;
  }

  #headerEnd(): number {
    const bytes = this.#pending;
    for (let i = 0; i + 3 < bytes.length; i++) {
      if (bytes[i] === 0x0d && bytes[i + 1] === 0x0a && bytes[i + 2] === 0x0d && bytes[i + 3] === 0x0a) {
        return i;
      }
    }
    return -1;
  }

  #parseRequestLine(line: string): void {
    const parts = StringPrototypeSplit(line, ' ');
    if (parts.length < 3) this.#fail('HPE_INVALID_METHOD', 'Invalid method encountered', 0);
    const method = parts[0];
    const index = methodIndex(method);
    if (index < 0) this.#fail('HPE_INVALID_METHOD', 'Invalid method encountered', method.length > 0 ? 1 : 0);
    const version = parts[2];
    if (!version.startsWith('HTTP/')) this.#fail('HPE_INVALID_VERSION', 'Invalid HTTP version', 0);
    this.#method = index;
    this.#url = parts[1];
    this.#readVersion(version);
  }

  #parseStatusLine(line: string): void {
    if (!(line.startsWith('HTTP/') || line.startsWith('RTSP/') || line.startsWith('ICE/'))) {
      this.#fail('HPE_INVALID_CONSTANT', 'Expected HTTP/, RTSP/ or ICE/', 0);
    }
    const firstSpace = line.indexOf(' ');
    if (firstSpace < 0) this.#fail('HPE_INVALID_VERSION', 'Invalid HTTP version', 0);
    this.#readVersion(StringPrototypeSlice(line, 0, firstSpace));
    const rest = StringPrototypeSlice(line, firstSpace + 1);
    const second = rest.indexOf(' ');
    const code = second >= 0 ? StringPrototypeSlice(rest, 0, second) : rest;
    this.#statusCode = Number(code);
    this.#statusMessage = second >= 0 ? StringPrototypeSlice(rest, second + 1) : '';
  }

  #readVersion(token: string): void {
    const slash = token.indexOf('/');
    const ver = slash >= 0 ? StringPrototypeSlice(token, slash + 1) : token;
    const dot = ver.indexOf('.');
    this.#major = Number(dot >= 0 ? StringPrototypeSlice(ver, 0, dot) : ver) || 1;
    this.#minor = Number(dot >= 0 ? StringPrototypeSlice(ver, dot + 1) : '1') || 0;
  }

  #addHeaderLine(line: string): void {
    const colon = line.indexOf(':');
    if (colon <= 0) this.#fail('HPE_INVALID_HEADER_TOKEN', 'Invalid header token', 0);
    const name = StringPrototypeSlice(line, 0, colon);
    if (!headerNameOk(name)) this.#fail('HPE_INVALID_HEADER_TOKEN', 'Invalid header token', 0);
    const value = StringPrototypeTrim(StringPrototypeSlice(line, colon + 1));
    this.#headerBytes += name.length + value.length;
    if (this.#headerBytes > this.#maxHeaderSize) this.#fail('HPE_HEADER_OVERFLOW', 'Header overflow', 0);
    if (this.#type === REQUEST) {
      if (this.#maxHeaderPairs < 0) {
        const raw = this.maxHeaderPairs;
        this.#maxHeaderPairs = typeof raw === 'number' && raw > 0 ? raw : 0;
      }
      this.#headerPairs += 2;
      if (this.#maxHeaderPairs > 0 && this.#headerPairs > this.#maxHeaderPairs) {
        this.#fail('HPE_HEADER_OVERFLOW', 'Header overflow', 0);
      }
    }
    ArrayPrototypePush(this.#fields, name);
    ArrayPrototypePush(this.#values, value);
    if (this.#fields.length === kMaxHeaderFieldsCount) this.#flushHeaders();
    const lower = StringPrototypeToLowerCase(name);
    const lowerValue = StringPrototypeToLowerCase(value);
    if (lower === 'connection') {
      if (lowerValue.includes('close')) this.#connectionClose = true;
      if (lowerValue.includes('keep-alive')) this.#connectionKeepAlive = true;
      if (lowerValue.includes('upgrade')) this.#upgrade = true;
    }
    if (lower === 'upgrade') this.#upgrade = true;
    if (lower === 'transfer-encoding') this.#transferEncoding = lowerValue;
    if (lower === 'content-length') this.#contentLength = value;
  }

  #flatHeaders(): string[] {
    const out: string[] = [];
    for (let i = 0; i < this.#fields.length; i++) {
      ArrayPrototypePush(out, this.#fields[i]);
      ArrayPrototypePush(out, this.#values[i] ?? '');
    }
    return out;
  }

  #flushHeaders(): void {
    const cb = this.#callback(kOnHeaders);
    const headers = this.#flatHeaders();
    const url = this.#url;
    this.#fields = [];
    this.#values = [];
    this.#url = '';
    this.#flushed = true;
    if (cb) cb.call(this, headers, url);
  }

  #finishHeaders(): void {
    const cb = this.#callback(kOnHeadersComplete);
    let headers: string[] | undefined;
    let url: string | undefined;
    if (this.#flushed) {
      if (this.#fields.length > 0 || this.#url.length > 0) this.#flushHeaders();
    } else {
      headers = this.#flatHeaders();
      url = this.#type === REQUEST ? this.#url : undefined;
    }
    const te = this.#transferEncoding;
    const cl = this.#contentLength;
    this.#fields = [];
    this.#values = [];
    this.#headerPairs = 0;
    this.#maxHeaderPairs = -1;

    let skipBody = false;
    if (cb) {
      const result = cb.call(
        this,
        this.#major,
        this.#minor,
        headers,
        this.#type === REQUEST ? this.#method : undefined,
        this.#type === REQUEST ? url : undefined,
        this.#type === RESPONSE ? this.#statusCode : undefined,
        this.#type === RESPONSE ? this.#statusMessage : undefined,
        this.#upgrade,
        this.#shouldKeepAlive(),
      );
      // llhttp: 1 skips the body and leaves the rest for the next message.
      if (result === 1) skipBody = true;
    }

    const noBody = this.#type === RESPONSE && (
      this.#statusCode === 204 ||
      this.#statusCode === 304 ||
      (this.#statusCode >= 100 && this.#statusCode < 200)
    );
    if (this.#upgrade || skipBody) {
      this.#completeMessage();
      return;
    }
    if (noBody) {
      this.#completeMessage();
      return;
    }
    if (te.includes('chunked')) {
      this.#bodyMode = 'chunk_size';
      return;
    }
    if (cl !== undefined) {
      const len = Number(cl);
      if (!NumberIsFinite(len) || len < 0) this.#fail('HPE_INVALID_CONTENT_LENGTH', 'Invalid Content-Length', 0);
      this.#remaining = len;
      if (len === 0) {
        this.#completeMessage();
        return;
      }
      this.#bodyMode = 'cl';
      return;
    }
    if (this.#type === REQUEST) {
      this.#completeMessage();
      return;
    }
    this.#bodyMode = 'eof';
  }

  #shouldKeepAlive(): boolean {
    if (this.#connectionClose) return false;
    if (this.#major === 1 && this.#minor === 0) return this.#connectionKeepAlive;
    return true;
  }

  #readContentLength(): boolean {
    if (this.#pending.length === 0) return false;
    const take = this.#pending.length < this.#remaining ? this.#pending.length : this.#remaining;
    this.#emitBody(this.#pending.subarray(0, take));
    this.#pending = this.#pending.subarray(take);
    this.#remaining -= take;
    if (this.#remaining === 0) {
      this.#completeMessage();
      return true;
    }
    return false;
  }

  #readChunkSize(): boolean {
    const at = findCrlf(this.#pending, 0);
    if (at < 0) return false;
    const line = latin1(this.#pending, 0, at);
    const semi = line.indexOf(';');
    const hex = StringPrototypeTrim(semi >= 0 ? StringPrototypeSlice(line, 0, semi) : line);
    const size = Number.parseInt(hex, 16);
    if (!NumberIsFinite(size) || size < 0) this.#fail('HPE_INVALID_CHUNK_SIZE', 'Invalid character in chunk size', 0);
    this.#pending = this.#pending.subarray(at + 2);
    if (size === 0) {
      // `0\r\n` ends the chunks. The message completes only after the trailer
      // block, which may be empty and is terminated by a blank line.
      // Trailers are their own header block, with a fresh `maxHeaderPairs` read.
      this.#headerPairs = 0;
      this.#maxHeaderPairs = -1;
      this.#fields = [];
      this.#values = [];
      this.#bodyMode = 'trailers';
      return true;
    }
    this.#chunkLeft = size;
    this.#bodyMode = 'chunk_data';
    return true;
  }

  #readChunkData(): boolean {
    if (this.#pending.length === 0) return false;
    const take = this.#pending.length < this.#chunkLeft ? this.#pending.length : this.#chunkLeft;
    this.#emitBody(this.#pending.subarray(0, take));
    this.#pending = this.#pending.subarray(take);
    this.#chunkLeft -= take;
    if (this.#chunkLeft === 0) {
      this.#bodyMode = 'chunk_crlf';
      return true;
    }
    return false;
  }

  #readChunkCrlf(): boolean {
    if (this.#pending.length < 2) return false;
    if (this.#pending[0] !== 0x0d || this.#pending[1] !== 0x0a) {
      this.#fail('HPE_STRICT', 'Missing expected CR after chunk data', 0);
    }
    this.#pending = this.#pending.subarray(2);
    this.#bodyMode = 'chunk_size';
    return true;
  }

  #readTrailers(): boolean {
    // Trailers end at the blank line. An empty trailer block is just CRLF.
    if (this.#pending.length >= 2 && this.#pending[0] === 0x0d && this.#pending[1] === 0x0a) {
      this.#pending = this.#pending.subarray(2);
      if (this.#fields.length > 0) this.#flushHeaders();
      this.#completeMessage();
      return true;
    }
    const at = findCrlf(this.#pending, 0);
    if (at < 0) return false;
    const line = latin1(this.#pending, 0, at);
    this.#pending = this.#pending.subarray(at + 2);
    if (line.length === 0) {
      if (this.#fields.length > 0) this.#flushHeaders();
      this.#completeMessage();
      return true;
    }
    this.#addHeaderLine(line);
    return true;
  }

  #emitBody(bytes: Uint8Array): void {
    if (bytes.length === 0) return;
    const cb = this.#callback(kOnBody);
    if (!cb) return;
    cb.call(this, Buffer.from(bytes));
  }

  #completeMessage(): void {
    this.#bodyMode = 'none';
    this.#headersDone = false;
    const cb = this.#callback(kOnMessageComplete);
    if (cb) cb.call(this);
  }
}

const httpParserBinding = {
  HTTPParser,
  methods,
  allMethods,
};

export { HTTPParser, methods, allMethods, httpParserBinding };
export { httpParserBinding as 'module.exports' };
export default httpParserBinding;
