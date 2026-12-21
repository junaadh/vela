// Ported from Node.js v26.12.1, lib/internal/http2/compat.js (MIT: see crates/vela-node/LICENSE).
// The HTTP/1-shaped request and response that `internal/http2/core` puts on a stream.
// The stream and the session live in core, which calls the Rust `vela:node/http2` binding.

import { Buffer } from 'node:buffer';
import EventEmitter from 'node:events';
import { Readable } from 'node:stream';
import type { NetSocketClass } from 'node:net';
import { codes } from 'node:internal/errors';

type HeaderObject = Record<string, string | number | string[]>;

interface CompatSession {
  socket: NetSocketClass;
  rst(stream: number, code: number): void;
  sendHeaders(stream: number, names: string[], values: string[], end: boolean): void;
  sendData(stream: number, data: Buffer, end: boolean): void;
}

interface CompatStream {
  incoming: Array<[string, string]>;
  destroyed: boolean;
  writableEnded: boolean;
  writableEndedLocal: boolean;
  endStreamSent: boolean;
  headersSent: boolean;
  headRequest: boolean;
  id: number;
  session: CompatSession;
  on(event: 'data', listener: (chunk: unknown) => void): void;
  on(event: 'end' | 'close', listener: () => void): void;
  once(event: 'finish', listener: () => void): void;
  end(): void;
  destroy(): void;
  pushStream?(
    headers: HeaderObject,
    options: Record<string, never>,
    callback: (err: Error | null, stream?: CompatStream) => void,
  ): void;
}

const {
  ArrayIsArray,
  ArrayPrototypePush,
  ObjectCreate,
  ObjectKeys,
  SafeMap,
} = primordials;

const {
  ERR_HTTP2_INVALID_STREAM,
  ERR_INVALID_ARG_TYPE,
  ERR_INVALID_ARG_VALUE,
  ERR_INVALID_HTTP_TOKEN,
  ERR_STREAM_WRITE_AFTER_END,
} = codes;

const HTTP_TOKEN = /^[!#$%&'*+\-.^_`|~0-9A-Za-z]+$/;
const NGHTTP2_NO_ERROR = 0;
const NGHTTP2_INTERNAL_ERROR = 2;

interface CodedError extends Error {
  code: string;
}

function coded(Ctor: new (message: string) => Error, code: string, message: string): CodedError {
  const err = new Ctor(message) as CodedError;
  err.code = code;
  return err;
}

function headerName(name: unknown): string {
  if (typeof name !== 'string') {
    throw new ERR_INVALID_ARG_TYPE('name', 'string', name);
  }
  const trimmed = name.trim();
  if (trimmed.startsWith(':')) {
    throw coded(TypeError, 'ERR_HTTP2_PSEUDOHEADER_NOT_ALLOWED', 'Cannot set HTTP/2 pseudo-headers');
  }
  if (!HTTP_TOKEN.test(trimmed)) {
    throw new ERR_INVALID_HTTP_TOKEN('Header name', trimmed);
  }
  return trimmed.toLowerCase();
}

export class Http2ServerRequest extends Readable {
  headers: HeaderObject;
  url: string;
  scheme: string;
  httpVersion = '2.0';
  httpVersionMajor = 2;
  httpVersionMinor = 0;
  #stream: CompatStream;
  #method: string;
  #timeout: VelaTimeout | undefined;

  constructor(stream: CompatStream, headers: HeaderObject) {
    super();
    this.#stream = stream;
    this.headers = headers;
    this.#method = String(headers[':method'] ?? 'GET');
    this.url = String(headers[':path'] ?? '/');
    this.scheme = String(headers[':scheme'] ?? '');
    stream.on('data', (chunk: unknown) => {
      this.push(chunk);
    });
    stream.on('end', () => {
      this.push(null);
    });
    stream.on('close', () => {
      if (this.#timeout !== undefined) clearTimeout(this.#timeout);
      // If the handler never read the request, dump it so 'end' fires.
      if (this.readableFlowing == null) this.resume();
    });
  }

  get complete(): boolean {
    return this.readableEnded || this.destroyed || this.#stream.destroyed;
  }

  get stream(): CompatStream {
    return this.#stream;
  }

  get method(): string {
    return this.#method;
  }

  set method(value: string) {
    if (typeof value !== 'string') {
      throw new ERR_INVALID_ARG_TYPE('method', 'string', value);
    }
    if (!HTTP_TOKEN.test(value)) {
      throw new ERR_INVALID_ARG_VALUE('method', value);
    }
    this.#method = value;
  }

  get authority(): string {
    const fromPseudo = this.headers[':authority'];
    if (typeof fromPseudo === 'string') return fromPseudo;
    const host = this.headers['host'];
    return typeof host === 'string' ? host : '';
  }

  get rawHeaders(): string[] {
    const pairs = this.#stream.incoming;
    const out: string[] = [];
    for (let i = 0; i < pairs.length; i++) {
      ArrayPrototypePush(out, pairs[i][0], pairs[i][1]);
    }
    return out;
  }

  get socket(): NetSocketClass {
    return this.#stream.session.socket;
  }

  get connection(): NetSocketClass {
    return this.socket;
  }

  setTimeout(msecs: number, callback?: () => void): this {
    if (this.destroyed || this.#stream.destroyed || this.#stream.writableEndedLocal) return this;
    if (this.#timeout !== undefined) clearTimeout(this.#timeout);
    if (callback) this.once('timeout', callback);
    this.#timeout = setTimeout(() => {
      this.#timeout = undefined;
      this.emit('timeout');
    }, msecs);
    this.#timeout.unref();
    return this;
  }

  _read(): void {}
}

export class Http2ServerResponse extends EventEmitter {
  statusCode = 200;
  sendDate = true;
  headersSent = false;
  req: Http2ServerRequest | null = null;
  #stream: CompatStream;
  #headers = new SafeMap<string, string | string[]>();
  #trailers: Array<[string, string]> = [];
  #finished = false;
  #destroyed = false;
  #closed = false;
  #timeout: VelaTimeout | undefined;

  constructor(stream: CompatStream) {
    super();
    this.#stream = stream;
    stream.on('close', () => {
      if (this.#closed) return;
      this.#closed = true;
      this.emit('finish');
      this.emit('close');
    });
  }

  get socket(): NetSocketClass | undefined {
    if (this.#closed) return undefined;
    return this.#stream.session.socket;
  }

  get connection(): NetSocketClass | undefined {
    return this.socket;
  }

  get stream(): CompatStream {
    return this.#stream;
  }

  get writableEnded(): boolean {
    return this.#finished;
  }

  get finished(): boolean {
    return this.#finished;
  }

  createPushResponse(
    headers: HeaderObject,
    callback?: (err: Error | null, response?: Http2ServerResponse) => void,
  ): void {
    if (typeof callback !== 'function') {
      throw new ERR_INVALID_ARG_TYPE('callback', 'function', callback);
    }
    if (this.#closed || this.#stream.destroyed) {
      process.nextTick(callback, coded(Error, 'ERR_HTTP2_INVALID_STREAM', 'The stream has been destroyed'));
      return;
    }
    const push = this.#stream.pushStream;
    if (push === undefined) {
      process.nextTick(callback, coded(Error, 'ERR_HTTP2_INVALID_STREAM', 'The stream has been destroyed'));
      return;
    }
    push.call(this.#stream, headers, {}, (err, pushed) => {
      if (err) {
        callback(err);
        return;
      }
      if (pushed === undefined) {
        callback(coded(Error, 'ERR_HTTP2_INVALID_STREAM', 'The stream has been destroyed'));
        return;
      }
      callback(null, new Http2ServerResponse(pushed));
    });
  }

  #sent(): void {
    if (this.headersSent) {
      throw coded(Error, 'ERR_HTTP2_HEADERS_SENT', 'Response has already been initiated.');
    }
  }

  setHeader(name?: string, value?: unknown): void {
    this.#sent();
    const key = headerName(name);
    if (value === undefined || value === null || typeof value === 'boolean') {
      throw coded(TypeError, 'ERR_HTTP2_INVALID_HEADER_VALUE', `Invalid value "${String(value)}" for header "${key}"`);
    }
    if (ArrayIsArray(value)) {
      const copy: string[] = [];
      for (let i = 0; i < value.length; i++) ArrayPrototypePush(copy, String(value[i]));
      this.#headers.set(key, copy);
      return;
    }
    this.#headers.set(key, String(value));
  }

  appendHeader(name?: string, value?: unknown): void {
    this.#sent();
    const key = headerName(name);
    if (value === undefined || value === null) {
      throw coded(TypeError, 'ERR_HTTP2_INVALID_HEADER_VALUE', `Invalid value "${String(value)}" for header "${key}"`);
    }
    const prev = this.#headers.get(key);
    const next = String(value);
    if (prev === undefined) this.#headers.set(key, next);
    else if (ArrayIsArray(prev)) ArrayPrototypePush(prev, next);
    else this.#headers.set(key, [prev, next]);
  }

  getHeader(name?: string): string | string[] | undefined {
    return this.#headers.get(headerName(name));
  }

  hasHeader(name?: string): boolean {
    return this.#headers.has(headerName(name));
  }

  removeHeader(name?: string): void {
    this.#sent();
    const key = headerName(name);
    if (key === 'date') this.sendDate = false;
    this.#headers.delete(key);
  }

  writeHead(statusCode: number, statusMessage?: string | HeaderObject, headers?: HeaderObject): this {
    this.#sent();
    this.statusCode = statusCode;
    let fields = headers;
    if (statusMessage !== undefined && typeof statusMessage !== 'string') fields = statusMessage;
    if (fields !== undefined) {
      const keys = ObjectKeys(fields);
      for (let i = 0; i < keys.length; i++) this.setHeader(keys[i], fields[keys[i]]);
    }
    this.#emitHeaders(false);
    return this;
  }

  getHeaderNames(): string[] {
    return Array.from(this.#headers.keys());
  }

  getHeaders(): HeaderObject {
    const out: HeaderObject = ObjectCreate(null);
    for (const [key, value] of this.#headers) out[key] = value;
    return out;
  }

  #emitHeaders(end: boolean): void {
    if (this.#stream.headRequest || this.#stream.writableEndedLocal) end = true;
    const names: string[] = [':status'];
    const values: string[] = [String(this.statusCode)];
    if (this.sendDate && !this.#headers.has('date')) {
      ArrayPrototypePush(names, 'date');
      ArrayPrototypePush(values, new Date().toUTCString());
    }
    for (const [key, value] of this.#headers) {
      if (ArrayIsArray(value)) {
        for (let i = 0; i < value.length; i++) {
          ArrayPrototypePush(names, key);
          ArrayPrototypePush(values, value[i]);
        }
      } else {
        ArrayPrototypePush(names, key);
        ArrayPrototypePush(values, value);
      }
    }
    this.#stream.session.sendHeaders(this.#stream.id, names, values, end);
    this.#stream.headersSent = true;
    if (end) this.#stream.writableEndedLocal = true;
    this.headersSent = true;
  }

  write(
    chunk: string | Buffer,
    encoding?: string | ((err?: Error | null) => void),
    cb?: (err?: Error | null) => void,
  ): boolean {
    if (typeof encoding === 'function') {
      cb = encoding;
      encoding = 'utf8';
    }
    let err: Error | undefined;
    if (this.#finished) err = new ERR_STREAM_WRITE_AFTER_END();
    else if (this.#closed) err = new ERR_HTTP2_INVALID_STREAM();
    else if (this.#destroyed) return false;
    else if (this.#stream.destroyed) err = new ERR_HTTP2_INVALID_STREAM();
    if (err !== undefined) {
      if (typeof cb === 'function') {
        // A socket read completes after nextTick. The test destroys the client
        // in this callback, and a read that finishes after destroy is dropped.
        setTimeout(cb, 0, err);
      }
      this.destroy(err);
      return false;
    }
    if (!this.#stream.headRequest) {
      const buf = typeof chunk === 'string' ? Buffer.from(chunk, encoding ?? 'utf8') : chunk;
      if (!this.headersSent) this.#emitHeaders(false);
      this.#stream.session.sendData(this.#stream.id, buf, false);
    }
    if (typeof cb === 'function') process.nextTick(cb);
    return true;
  }

  end(
    chunk?: string | Buffer | (() => void) | null,
    encoding?: string | (() => void),
    cb?: () => void,
  ): this {
    if (typeof chunk === 'function') {
      cb = chunk;
      chunk = null;
    } else if (typeof encoding === 'function') {
      cb = encoding;
      encoding = 'utf8';
    }
    if (this.#closed || this.#finished) {
      if (typeof cb === 'function') process.nextTick(cb);
      return this;
    }
    if (typeof chunk === 'string' || Buffer.isBuffer(chunk)) {
      this.write(chunk, typeof encoding === 'string' ? encoding : 'utf8');
    }
    this.#finished = true;
    if (typeof cb === 'function') {
      if (this.#stream.writableEnded) this.once('finish', cb);
      else this.#stream.once('finish', cb);
    }
    const trailers = this.#trailers.length > 0;
    if (!this.headersSent) {
      this.#emitHeaders(!trailers);
    } else if (!trailers && !this.#stream.endStreamSent) {
      this.#stream.session.sendData(this.#stream.id, Buffer.alloc(0), true);
    }
    if (trailers) {
      const names: string[] = [];
      const values: string[] = [];
      for (let i = 0; i < this.#trailers.length; i++) {
        ArrayPrototypePush(names, this.#trailers[i][0]);
        ArrayPrototypePush(values, this.#trailers[i][1]);
      }
      this.#stream.session.sendHeaders(this.#stream.id, names, values, true);
    }
    this.#stream.writableEndedLocal = true;
    this.headersSent = true;
    if (this.#timeout !== undefined) clearTimeout(this.#timeout);
    if (!this.#stream.writableEnded) this.#stream.end();
    return this;
  }

  setTimeout(msecs: number, callback?: () => void): this {
    if (this.#finished || this.#destroyed || this.#stream.destroyed) return this;
    if (this.#timeout !== undefined) clearTimeout(this.#timeout);
    if (callback) this.once('timeout', callback);
    this.#timeout = setTimeout(() => {
      this.#timeout = undefined;
      this.emit('timeout');
    }, msecs);
    this.#timeout.unref();
    return this;
  }

  addTrailers(headers: HeaderObject): void {
    const keys = ObjectKeys(headers);
    for (let i = 0; i < keys.length; i++) this.setTrailer(keys[i], headers[keys[i]]);
  }

  setTrailer(name?: string, value?: unknown): void {
    const key = headerName(name);
    if (value === undefined || value === null || typeof value === 'boolean') {
      throw coded(TypeError, 'ERR_HTTP2_INVALID_HEADER_VALUE', `Invalid value "${String(value)}" for header "${key}"`);
    }
    ArrayPrototypePush(this.#trailers, [key, String(value)]);
  }

  writeEarlyHints(hints: HeaderObject): void {
    if (hints === null || typeof hints !== 'object' || ArrayIsArray(hints)) {
      throw new ERR_INVALID_ARG_TYPE('hints', 'Object', hints);
    }
    const link = hints['link'];
    if (ArrayIsArray(link) && link.length === 0) return;
    const names: string[] = [':status'];
    const values: string[] = ['103'];
    const keys = ObjectKeys(hints);
    for (let i = 0; i < keys.length; i++) {
      const value = hints[keys[i]];
      if (ArrayIsArray(value)) {
        if (value.length === 0) continue;
        ArrayPrototypePush(names, keys[i].toLowerCase());
        ArrayPrototypePush(values, value.join(', '));
      } else if (value !== undefined) {
        ArrayPrototypePush(names, keys[i].toLowerCase());
        ArrayPrototypePush(values, String(value));
      }
    }
    this.#stream.session.sendHeaders(this.#stream.id, names, values, false);
  }

  destroy(err?: Error | string): this {
    if (this.#destroyed) return this;
    this.#destroyed = true;
    if (this.#timeout !== undefined) clearTimeout(this.#timeout);
    // close() already sent the RST. A second RST, especially an error code,
    // arrives before the peer delivers 'end' and turns a clean close into a
    // stream error.
    if (this.#closed || this.#stream.destroyed) return this;
    const code = err !== undefined ? NGHTTP2_INTERNAL_ERROR : NGHTTP2_NO_ERROR;
    this.#stream.session.rst(this.#stream.id, code);
    this.#stream.writableEndedLocal = true;
    this.#stream.destroy();
    return this;
  }
}

const compat = { Http2ServerRequest, Http2ServerResponse };
export default compat;
export { compat as 'module.exports' };
