// Ported from Node.js v26.12.1, lib/internal/http2/compat.js (MIT: see crates/vela-node/LICENSE).

import { _checkIsHttpToken as checkIsHttpToken } from 'node:_http_common';
import assert from 'node:internal/assert';
import { codes, hideStackFrames } from 'node:internal/errors';
import type { Http2Session, ServerHttp2Stream } from 'node:internal/http2/core';
import {
  assertValidPseudoHeader,
  getAuthority,
  kProxySocket,
  kRequest,
  kSocket,
  type HeaderMap,
} from 'node:internal/http2/util';
import {
  validateFunction,
  validateLinkHeaderValue,
  validateObject,
  validateString,
} from 'node:internal/validators';
import Stream, { Readable, type ReadableOptions } from 'node:stream';
import { http2Binding } from 'vela:node/http2';

const {
  ArrayIsArray,
  Boolean,
  ObjectAssign,
  ObjectPrototypeHasOwnProperty: ObjectHasOwn,
  ObjectKeys,
  Proxy,
  ReflectGet,
  ReflectGetPrototypeOf,
  ReflectSet,
  Symbol,
} = primordials;

const {
  HTTP2_HEADER_AUTHORITY,
  HTTP2_HEADER_CONNECTION,
  HTTP2_HEADER_METHOD,
  HTTP2_HEADER_PATH,
  HTTP2_HEADER_SCHEME,
  HTTP2_HEADER_STATUS,

  HTTP_STATUS_CONTINUE,
  HTTP_STATUS_EARLY_HINTS,
  HTTP_STATUS_EXPECTATION_FAILED,
  HTTP_STATUS_METHOD_NOT_ALLOWED,
  HTTP_STATUS_OK,
} = http2Binding.constants;
const {
  ERR_HTTP2_HEADERS_SENT,
  ERR_HTTP2_INFO_STATUS_NOT_ALLOWED,
  ERR_HTTP2_INVALID_HEADER_VALUE,
  ERR_HTTP2_INVALID_STREAM,
  ERR_HTTP2_NO_SOCKET_MANIPULATION,
  ERR_HTTP2_PSEUDOHEADER_NOT_ALLOWED,
  ERR_HTTP2_STATUS_INVALID,
  ERR_INVALID_ARG_VALUE,
  ERR_INVALID_HTTP_TOKEN,
  ERR_STREAM_WRITE_AFTER_END,
} = codes;

const kBeginSend: unique symbol = Symbol('begin-send') as typeof kBeginSend;
const kState: unique symbol = Symbol('state') as typeof kState;
const kStream: unique symbol = Symbol('stream') as typeof kStream;
const kResponse: unique symbol = Symbol('response') as typeof kResponse;
const kHeaders: unique symbol = Symbol('headers') as typeof kHeaders;
const kRawHeaders: unique symbol = Symbol('rawHeaders') as typeof kRawHeaders;
const kTrailers: unique symbol = Symbol('trailers') as typeof kTrailers;
const kRawTrailers: unique symbol = Symbol('rawTrailers') as typeof kRawTrailers;
const kSetHeader: unique symbol = Symbol('setHeader') as typeof kSetHeader;
const kAppendHeader: unique symbol = Symbol('appendHeader') as typeof kAppendHeader;
const kAborted: unique symbol = Symbol('aborted') as typeof kAborted;

/** A stream, with the request and the response on it. */
type CompatStream = ServerHttp2Stream & {
  [kRequest]?: Http2ServerRequest | null;
  [kResponse]?: Http2ServerResponse;
  [kProxySocket]?: object | null;
};

type Fail = (error?: Error | null) => void;

interface RequestState {
  closed: boolean;
  didRead: boolean;
}

interface ResponseState {
  closed: boolean;
  ending: boolean;
  destroyed: boolean;
  headRequest: boolean;
  sendDate: boolean;
  statusCode: number;
}

/** What of a server `onServerStream` needs. */
interface CompatServer {
  emit(event: string, ...args: unknown[]): boolean;
  listenerCount(event: string): number;
}

let statusMessageWarned = false;
let statusConnectionHeaderWarned = false;

// Defines and implements an API compatibility layer on top of the core
// HTTP/2 implementation, intended to provide an interface that is as
// close as possible to the current require('http') API

const assertValidHeader = hideStackFrames((name: string, value: unknown): void => {
  if (name === '' ||
      typeof name !== 'string' ||
      name.includes(' ')) {
    throw new ERR_INVALID_HTTP_TOKEN.HideStackFramesError('Header name', name);
  }
  if (isPseudoHeader(name)) {
    throw new ERR_HTTP2_PSEUDOHEADER_NOT_ALLOWED.HideStackFramesError();
  }
  if (value === undefined || value === null) {
    throw new ERR_HTTP2_INVALID_HEADER_VALUE.HideStackFramesError(value, name);
  }
  if (!isConnectionHeaderAllowed(name, value)) {
    connectionHeaderMessageWarn();
  }
});

function isPseudoHeader(name: string): boolean {
  switch (name) {
    case HTTP2_HEADER_STATUS:    // :status
    case HTTP2_HEADER_METHOD:    // :method
    case HTTP2_HEADER_PATH:      // :path
    case HTTP2_HEADER_AUTHORITY: // :authority
    case HTTP2_HEADER_SCHEME:    // :scheme
      return true;
    default:
      return false;
  }
}

function statusMessageWarn(): void {
  if (statusMessageWarned === false) {
    process.emitWarning(
      'Status message is not supported by HTTP/2 (RFC7540 8.1.2.4)',
      'UnsupportedWarning',
    );
    statusMessageWarned = true;
  }
}

function isConnectionHeaderAllowed(name: string, value: unknown): boolean {
  return name !== HTTP2_HEADER_CONNECTION ||
         value === 'trailers';
}

function connectionHeaderMessageWarn(): void {
  if (statusConnectionHeaderWarned === false) {
    process.emitWarning(
      'The provided connection header is not valid, ' +
      'the value will be dropped from the header and ' +
      'will never be in use.',
      'UnsupportedWarning',
    );
    statusConnectionHeaderWarned = true;
  }
}

function onStreamData(this: CompatStream, chunk: unknown): void {
  const request = this[kRequest];
  if (request != null && !request.push(chunk))
    this.pause();
}

function onStreamTrailers(this: CompatStream, trailers: HeaderMap, flags: number, rawTrailers: string[]): void {
  const request = this[kRequest];
  if (request != null) {
    ObjectAssign(request[kTrailers], trailers);
    request[kRawTrailers].push(...rawTrailers);
  }
}

function onStreamEnd(this: CompatStream): void {
  // Cause the request stream to end as well.
  const request = this[kRequest];
  if (request !== undefined)
    this[kRequest]!.push(null);
}

function onStreamError(error: Error): void {
  // This is purposefully left blank
  //
  // errors in compatibility mode are
  // not forwarded to the request
  // and response objects.
}

function onRequestPause(this: Http2ServerRequest): void {
  this[kStream].pause();
}

function onRequestResume(this: Http2ServerRequest): void {
  this[kStream].resume();
}

function onStreamDrain(this: CompatStream): void {
  const response = this[kResponse];
  if (response !== undefined)
    response.emit('drain');
}

function onStreamAbortedRequest(this: CompatStream): void {
  const request = this[kRequest];
  if (request != null && request[kState].closed === false) {
    request[kAborted] = true;
    request.emit('aborted');
  }
}

function onStreamAbortedResponse(): void {
  // non-op for now
}

function resumeStream(stream: CompatStream): void {
  stream.resume();
}

const proxySocketHandler: ProxyHandler<CompatStream> = {
  has(stream, prop) {
    const ref = stream.session !== undefined ? stream.session[kSocket]! : stream;
    return (prop in stream) || (prop in ref);
  },

  get(stream, prop) {
    switch (prop) {
      case 'on':
      case 'once':
      case 'end':
      case 'emit':
      case 'destroy':
        return stream[prop].bind(stream);
      case 'writable':
      case 'destroyed':
        return stream[prop];
      case 'readable': {
        if (stream.destroyed)
          return false;
        const request = stream[kRequest];
        return request ? request.readable : stream.readable;
      }
      case 'setTimeout': {
        const session = stream.session;
        if (session !== undefined)
          return session.setTimeout.bind(session);
        return stream.setTimeout.bind(stream);
      }
      case 'write':
      case 'read':
      case 'pause':
      case 'resume':
        throw new ERR_HTTP2_NO_SOCKET_MANIPULATION();
      default: {
        const ref = stream.session !== undefined ?
          stream.session[kSocket]! : stream;
        const value: unknown = ReflectGet(ref, prop);
        return typeof value === 'function' ?
          value.bind(ref) :
          value;
      }
    }
  },
  getPrototypeOf(stream) {
    if (stream.session !== undefined)
      return ReflectGetPrototypeOf(stream.session[kSocket]!);
    return ReflectGetPrototypeOf(stream);
  },
  set(stream, prop, value) {
    switch (prop) {
      case 'writable':
      case 'readable':
      case 'destroyed':
      case 'on':
      case 'once':
      case 'end':
      case 'emit':
      case 'destroy':
        ReflectSet(stream, prop, value);
        return true;
      case 'setTimeout': {
        const session = stream.session;
        if (session !== undefined)
          session.setTimeout = value;
        else
          stream.setTimeout = value;
        return true;
      }
      case 'write':
      case 'read':
      case 'pause':
      case 'resume':
        throw new ERR_HTTP2_NO_SOCKET_MANIPULATION();
      default: {
        const ref = stream.session !== undefined ?
          stream.session[kSocket]! : stream;
        ReflectSet(ref, prop, value);
        return true;
      }
    }
  },
};

function onStreamCloseRequest(this: CompatStream): void {
  const req = this[kRequest];

  if (req == null)
    return;

  const state = req[kState];
  state.closed = true;

  req.push(null);
  // If the user didn't interact with incoming data and didn't pipe it,
  // dump it for compatibility with http1
  if (!state.didRead && !req._readableState.resumeScheduled)
    req.resume();

  this[kProxySocket] = null;
  this[kRequest] = undefined;

  req.emit('close');
}

function onStreamTimeoutRequest(this: CompatStream): void {
  this[kRequest]!.emit('timeout');
}

function onStreamTimeoutResponse(this: CompatStream): void {
  this[kResponse]!.emit('timeout');
}

class Http2ServerRequest extends Readable {
  declare [kState]: RequestState;
  declare [kHeaders]: HeaderMap;
  declare [kRawHeaders]: string[];
  declare [kTrailers]: HeaderMap;
  declare [kRawTrailers]: string[];
  declare [kStream]: CompatStream;
  declare [kAborted]: boolean;

  constructor(stream: CompatStream, headers: HeaderMap, options: ReadableOptions | undefined, rawHeaders: string[]) {
    super({ autoDestroy: false, ...options });
    this[kState] = {
      closed: false,
      didRead: false,
    };
    // Headers in HTTP/1 are not initialized using Object.create(null) which,
    // although preferable, would simply break too much code. Ergo header
    // initialization using Object.create(null) in HTTP/2 is intentional.
    this[kHeaders] = headers;
    this[kRawHeaders] = rawHeaders;
    this[kTrailers] = {};
    this[kRawTrailers] = [];
    this[kStream] = stream;
    this[kAborted] = false;
    stream[kProxySocket] = null;
    stream[kRequest] = this;

    // Pause the stream..
    stream.on('trailers', onStreamTrailers);
    stream.on('end', onStreamEnd);
    stream.on('error', onStreamError);
    stream.on('aborted', onStreamAbortedRequest);
    stream.on('close', onStreamCloseRequest);
    stream.on('timeout', onStreamTimeoutRequest);
    this.on('pause', onRequestPause);
    this.on('resume', onRequestResume);
  }

  get aborted(): boolean {
    return this[kAborted];
  }

  get complete(): boolean {
    return this[kAborted] ||
           this.readableEnded ||
           this[kState].closed ||
           this[kStream].destroyed;
  }

  get stream(): CompatStream {
    return this[kStream];
  }

  get headers(): HeaderMap {
    return this[kHeaders];
  }

  get rawHeaders(): string[] {
    return this[kRawHeaders];
  }

  get trailers(): HeaderMap {
    return this[kTrailers];
  }

  get rawTrailers(): string[] {
    return this[kRawTrailers];
  }

  get httpVersionMajor(): number {
    return 2;
  }

  get httpVersionMinor(): number {
    return 0;
  }

  get httpVersion(): string {
    return '2.0';
  }

  get socket(): object | undefined {
    const stream = this[kStream];
    const proxySocket = stream[kProxySocket];
    if (proxySocket === null)
      return stream[kProxySocket] = new Proxy(stream, proxySocketHandler);
    return proxySocket;
  }

  get connection(): object | undefined {
    return this.socket;
  }

  _read(nread: number): void {
    const state = this[kState];
    assert(!state.closed);
    if (!state.didRead) {
      state.didRead = true;
      this[kStream].on('data', onStreamData);
    } else {
      process.nextTick(resumeStream, this[kStream]);
    }
  }

  get method(): unknown {
    return this[kHeaders][HTTP2_HEADER_METHOD];
  }

  set method(method: string) {
    validateString(method, 'method');
    if (method.trim() === '')
      throw new ERR_INVALID_ARG_VALUE('method', method);

    this[kHeaders][HTTP2_HEADER_METHOD] = method;
  }

  get authority(): unknown {
    return getAuthority(this[kHeaders]);
  }

  get scheme(): unknown {
    return this[kHeaders][HTTP2_HEADER_SCHEME];
  }

  get url(): unknown {
    return this[kHeaders][HTTP2_HEADER_PATH];
  }

  set url(url: unknown) {
    this[kHeaders][HTTP2_HEADER_PATH] = url;
  }

  setTimeout(msecs: number, callback?: () => void): this {
    if (!this[kState].closed)
      this[kStream].setTimeout(msecs, callback);
    return this;
  }
}

function onStreamTrailersReady(this: CompatStream): void {
  this.sendTrailers(this[kResponse]![kTrailers]);
}

function onStreamCloseResponse(this: CompatStream): void {
  const res = this[kResponse];

  if (res === undefined)
    return;

  const state = res[kState];

  if (this.headRequest !== state.headRequest)
    return;

  state.closed = true;

  this[kProxySocket] = null;

  this.removeListener('wantTrailers', onStreamTrailersReady);
  this[kResponse] = undefined;

  res.emit('finish');
  res.emit('close');
}

class Http2ServerResponse extends Stream {
  declare [kState]: ResponseState;
  declare [kHeaders]: HeaderMap;
  declare [kTrailers]: HeaderMap;
  declare [kStream]: CompatStream;
  declare writable: boolean;
  declare req: Http2ServerRequest | null | undefined;

  constructor(stream: CompatStream, options?: object) {
    super(options);
    this[kState] = {
      closed: false,
      ending: false,
      destroyed: false,
      headRequest: false,
      sendDate: true,
      statusCode: HTTP_STATUS_OK,
    };
    this[kHeaders] = { __proto__: null };
    this[kTrailers] = { __proto__: null };
    this[kStream] = stream;
    stream[kProxySocket] = null;
    stream[kResponse] = this;
    this.writable = true;
    this.req = stream[kRequest];
    stream.on('drain', onStreamDrain);
    stream.on('aborted', onStreamAbortedResponse);
    stream.on('close', onStreamCloseResponse);
    stream.on('wantTrailers', onStreamTrailersReady);
    stream.on('timeout', onStreamTimeoutResponse);
  }

  // User land modules such as finalhandler just check truthiness of this
  // but if someone is actually trying to use this for more than that
  // then we simply can't support such use cases
  get _header(): boolean {
    return this.headersSent;
  }

  get writableEnded(): boolean {
    const state = this[kState];
    return state.ending;
  }

  get finished(): boolean {
    const state = this[kState];
    return state.ending;
  }

  get socket(): object | undefined {
    // This is compatible with http1 which removes socket reference
    // only from ServerResponse but not IncomingMessage
    if (this[kState].closed)
      return undefined;

    const stream = this[kStream];
    const proxySocket = stream[kProxySocket];
    if (proxySocket === null)
      return stream[kProxySocket] = new Proxy(stream, proxySocketHandler);
    return proxySocket;
  }

  get connection(): object | undefined {
    return this.socket;
  }

  get stream(): CompatStream {
    return this[kStream];
  }

  get headersSent(): boolean {
    return this[kStream].headersSent;
  }

  get sendDate(): boolean {
    return this[kState].sendDate;
  }

  set sendDate(bool: unknown) {
    this[kState].sendDate = Boolean(bool);
  }

  get statusCode(): number {
    return this[kState].statusCode;
  }

  get writableCorked(): number {
    return this[kStream].writableCorked;
  }

  get writableHighWaterMark(): number {
    return this[kStream].writableHighWaterMark;
  }

  get writableObjectMode(): boolean {
    return this[kStream].writableObjectMode;
  }

  get writableFinished(): boolean {
    return this[kStream].writableFinished;
  }

  get writableLength(): number {
    return this[kStream].writableLength;
  }

  get writableNeedDrain(): boolean {
    return this[kStream].writableNeedDrain;
  }

  set statusCode(code: number) {
    code |= 0;
    if (code >= 100 && code < 200)
      throw new ERR_HTTP2_INFO_STATUS_NOT_ALLOWED();
    if (code < 100 || code > 599)
      throw new ERR_HTTP2_STATUS_INVALID(code);
    this[kState].statusCode = code;
  }

  setTrailer(name: string, value: unknown): void {
    validateString(name, 'name');
    name = name.trim().toLowerCase();
    assertValidHeader(name, value);
    this[kTrailers][name] = value;
  }

  addTrailers(headers: Record<string, unknown>): void {
    const keys = ObjectKeys(headers);
    let key = '';
    for (let i = 0; i < keys.length; i++) {
      key = keys[i];
      this.setTrailer(key, headers[key]);
    }
  }

  getHeader(name: string): unknown {
    validateString(name, 'name');
    name = name.trim().toLowerCase();
    return this[kHeaders][name];
  }

  getHeaderNames(): string[] {
    return ObjectKeys(this[kHeaders]);
  }

  getHeaders(): HeaderMap {
    const headers: HeaderMap = { __proto__: null };
    const source = this[kHeaders];
    const keys = ObjectKeys(source);
    for (let index = 0; index < keys.length; index++) {
      const key = keys[index];
      headers[key] = source[key];
    }
    return headers;
  }

  hasHeader(name: string): boolean {
    validateString(name, 'name');
    name = name.trim().toLowerCase();
    return ObjectHasOwn(this[kHeaders], name);
  }

  removeHeader(name: string): void {
    validateString(name, 'name');
    if (this[kStream].headersSent)
      throw new ERR_HTTP2_HEADERS_SENT();

    name = name.trim().toLowerCase();

    if (name === 'date') {
      this[kState].sendDate = false;

      return;
    }

    delete this[kHeaders][name];
  }

  setHeader(name: string, value: unknown): void {
    validateString(name, 'name');
    if (this[kStream].headersSent)
      throw new ERR_HTTP2_HEADERS_SENT();

    this[kSetHeader](name, value);
  }

  [kSetHeader](name: string, value: unknown): void {
    name = name.trim().toLowerCase();
    assertValidHeader(name, value);

    if (!isConnectionHeaderAllowed(name, value)) {
      return;
    }

    if (name[0] === ':')
      assertValidPseudoHeader(name);
    else if (!checkIsHttpToken(name))
      this.destroy(new ERR_INVALID_HTTP_TOKEN('Header name', name));

    this[kHeaders][name] = value;
  }

  appendHeader(name: string, value: unknown): void {
    validateString(name, 'name');
    if (this[kStream].headersSent)
      throw new ERR_HTTP2_HEADERS_SENT();

    this[kAppendHeader](name, value);
  }

  [kAppendHeader](name: string, value: unknown): void {
    name = name.trim().toLowerCase();
    assertValidHeader(name, value);

    if (!isConnectionHeaderAllowed(name, value)) {
      return;
    }

    if (name[0] === ':')
      assertValidPseudoHeader(name);
    else if (!checkIsHttpToken(name))
      this.destroy(new ERR_INVALID_HTTP_TOKEN('Header name', name));

    // Handle various possible cases the same as OutgoingMessage.appendHeader:
    const headers = this[kHeaders];
    if (headers === null || !headers[name]) {
      return this.setHeader(name, value);
    }

    if (!ArrayIsArray(headers[name])) {
      headers[name] = [headers[name]];
    }

    const existingValues = headers[name] as unknown[];
    if (ArrayIsArray(value)) {
      for (let i = 0, length = value.length; i < length; i++) {
        existingValues.push(value[i]);
      }
    } else {
      existingValues.push(value);
    }
  }

  get statusMessage(): string {
    statusMessageWarn();

    return '';
  }

  set statusMessage(msg: string) {
    statusMessageWarn();
  }

  flushHeaders(): void {
    const state = this[kState];
    if (!state.closed && !this[kStream].headersSent)
      this.writeHead(state.statusCode);
  }

  writeHead(statusCode: number, statusMessage?: unknown, headers?: unknown): this {
    const state = this[kState];

    if (state.closed || this.stream.destroyed || this.stream.closed)
      return this;
    if (this[kStream].headersSent)
      throw new ERR_HTTP2_HEADERS_SENT();

    if (typeof statusMessage === 'string')
      statusMessageWarn();

    if (headers === undefined && typeof statusMessage === 'object')
      headers = statusMessage;

    let i: number;
    if (ArrayIsArray(headers)) {
      if (this[kHeaders]) {
        // Headers in obj should override previous headers but still
        // allow explicit duplicates. To do so, we first remove any
        // existing conflicts, then use appendHeader. This is the
        // slow path, which only applies when you use setHeader and
        // then pass headers in writeHead too.

        // We need to handle both the tuple and flat array formats, just
        // like the logic further below.
        if (headers.length && ArrayIsArray(headers[0])) {
          for (let n = 0; n < headers.length; n += 1) {
            const key = headers[n + 0][0];
            this.removeHeader(key);
          }
        } else {
          for (let n = 0; n < headers.length; n += 2) {
            const key = headers[n + 0];
            this.removeHeader(key);
          }
        }
      }

      // Append all the headers provided in the array:
      if (headers.length && ArrayIsArray(headers[0])) {
        for (i = 0; i < headers.length; i++) {
          const header = headers[i];
          this[kAppendHeader](header[0], header[1]);
        }
      } else {
        if (headers.length % 2 !== 0) {
          throw new ERR_INVALID_ARG_VALUE('headers', headers);
        }

        for (i = 0; i < headers.length; i += 2) {
          this[kAppendHeader](headers[i], headers[i + 1]);
        }
      }
    } else if (typeof headers === 'object') {
      const keys = ObjectKeys(headers!);
      let key = '';
      for (i = 0; i < keys.length; i++) {
        key = keys[i];
        this[kSetHeader](key, (headers as HeaderMap)[key]);
      }
    }

    state.statusCode = statusCode;
    this[kBeginSend]();

    return this;
  }

  cork(): void {
    this[kStream].cork();
  }

  uncork(): void {
    this[kStream].uncork();
  }

  write(chunk: unknown, encoding?: string | Fail | null, cb?: Fail): boolean {
    const state = this[kState];

    if (typeof encoding === 'function') {
      cb = encoding;
      encoding = 'utf8';
    }

    let err: Error | undefined;
    if (state.ending) {
      err = new ERR_STREAM_WRITE_AFTER_END();
    } else if (state.closed) {
      err = new ERR_HTTP2_INVALID_STREAM();
    } else if (state.destroyed) {
      return false;
    }

    if (err) {
      if (typeof cb === 'function')
        process.nextTick(cb, err);
      this.destroy(err);
      return false;
    }

    const stream = this[kStream];
    if (!stream.headersSent)
      this.writeHead(state.statusCode);
    return stream.write(chunk, encoding, cb);
  }

  end(chunk?: unknown, encoding?: string | Fail | null, cb?: Fail): this {
    const stream = this[kStream];
    const state = this[kState];

    if (typeof chunk === 'function') {
      cb = chunk as Fail;
      chunk = null;
    } else if (typeof encoding === 'function') {
      cb = encoding;
      encoding = 'utf8';
    }

    if ((state.closed || state.ending) &&
        state.headRequest === stream.headRequest) {
      if (typeof cb === 'function') {
        process.nextTick(cb);
      }
      return this;
    }

    if (chunk !== null && chunk !== undefined)
      this.write(chunk, encoding);

    state.headRequest = stream.headRequest;
    state.ending = true;

    if (typeof cb === 'function') {
      if (stream.writableEnded)
        this.once('finish', cb);
      else
        stream.once('finish', cb);
    }

    if (!stream.headersSent)
      this.writeHead(this[kState].statusCode);

    if (this[kState].closed || stream.destroyed)
      onStreamCloseResponse.call(stream);
    else
      stream.end();

    return this;
  }

  destroy(err?: Error | null): void {
    if (this[kState].destroyed)
      return;

    this[kState].destroyed = true;
    this[kStream].destroy(err);
  }

  setTimeout(msecs: number, callback?: () => void): void {
    if (this[kState].closed)
      return;
    this[kStream].setTimeout(msecs, callback);
  }

  createPushResponse(headers: HeaderMap, callback: (error: Error | null, response?: Http2ServerResponse) => void): void {
    validateFunction(callback, 'callback');
    if (this[kState].closed) {
      process.nextTick(callback, new ERR_HTTP2_INVALID_STREAM());
      return;
    }
    this[kStream].pushStream(headers, {}, (err, stream, headers, options) => {
      if (err) {
        callback(err);
        return;
      }
      callback(null, new Http2ServerResponse(stream!));
    });
  }

  [kBeginSend](): void {
    const state = this[kState];
    const headers = this[kHeaders];
    headers[HTTP2_HEADER_STATUS] = state.statusCode;
    const options = {
      endStream: state.ending,
      waitForTrailers: true,
      sendDate: state.sendDate,
    };
    this[kStream].respond(headers, options);
  }

  writeInformation(statusCode: number, headers?: HeaderMap | null): boolean {
    if (typeof statusCode !== 'number' ||
        statusCode < 100 || statusCode > 199) {
      throw new ERR_HTTP2_STATUS_INVALID(statusCode);
    }
    if (statusCode === 101) {
      throw new ERR_HTTP2_STATUS_INVALID(statusCode);
    }

    const stream = this[kStream];

    if (stream.headersSent || this[kState].closed)
      return false;

    const outHeaders: HeaderMap = { __proto__: null };
    if (headers !== undefined && headers !== null) {
      validateObject(headers, 'headers');
      const keys = ObjectKeys(headers);
      for (let i = 0; i < keys.length; i++) {
        outHeaders[keys[i]] = headers[keys[i]];
      }
    }
    outHeaders[HTTP2_HEADER_STATUS] = statusCode;

    stream.additionalHeaders(outHeaders);
    return true;
  }

  // TODO doesn't support callbacks
  writeContinue(): boolean {
    return this.writeInformation(HTTP_STATUS_CONTINUE);
  }

  writeEarlyHints(hints: Record<string, unknown>): boolean {
    validateObject(hints, 'hints');

    const headers: HeaderMap = { __proto__: null };

    const linkHeaderValue = validateLinkHeaderValue(hints.link);

    for (const key of ObjectKeys(hints)) {
      if (key !== 'link') {
        const name = key.trim().toLowerCase();
        assertValidHeader(name, hints[key]);
        if (!checkIsHttpToken(name))
          throw new ERR_INVALID_HTTP_TOKEN('Header name', name);
        headers[name] = hints[key];
      }
    }

    if (linkHeaderValue.length === 0) {
      return false;
    }

    headers.Link = linkHeaderValue;

    return this.writeInformation(HTTP_STATUS_EARLY_HINTS, headers);
  }
}

function onServerStream(
  this: CompatServer,
  ServerRequest: typeof Http2ServerRequest,
  ServerResponse: typeof Http2ServerResponse,
  stream: CompatStream,
  headers: HeaderMap,
  flags: number,
  rawHeaders: string[],
): void {
  const server = this;
  const request = new ServerRequest(stream, headers, undefined, rawHeaders);
  const response = new ServerResponse(stream);

  // Check for the CONNECT method
  const method = headers[HTTP2_HEADER_METHOD];
  if (method === 'CONNECT') {
    if (!server.emit('connect', request, response)) {
      response.statusCode = HTTP_STATUS_METHOD_NOT_ALLOWED;
      response.end();
    }
    return;
  }

  // Check for Expectations
  if (headers.expect !== undefined) {
    if (headers.expect === '100-continue') {
      if (server.listenerCount('checkContinue')) {
        server.emit('checkContinue', request, response);
      } else {
        response.writeContinue();
        server.emit('request', request, response);
      }
    } else if (server.listenerCount('checkExpectation')) {
      server.emit('checkExpectation', request, response);
    } else {
      response.statusCode = HTTP_STATUS_EXPECTATION_FAILED;
      response.end();
    }
    return;
  }

  server.emit('request', request, response);
}

export {
  onServerStream,
  Http2ServerRequest,
  Http2ServerResponse,
};
