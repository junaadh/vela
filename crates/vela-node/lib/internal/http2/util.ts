// Ported from Node.js v26.12.1, lib/internal/http2/util.js (MIT: see crates/vela-node/LICENSE).
// The helpers that do not touch nghttp2. Session state, the settings buffers, and
// `updateOptionsBuffer` stay out until `internalBinding('http2')` exists: calling
// that binding at load time would make `require('internal/http2/util')` throw.

import { codes, getMessage } from 'node:internal/errors';

const {
  ArrayIsArray,
  Error,
  SafeSet,
  Symbol,
} = primordials;

const {
  ERR_HTTP2_INVALID_PSEUDOHEADER,
  ERR_HTTP2_INVALID_SETTING_VALUE,
  ERR_INVALID_ARG_TYPE,
} = codes;

const kAuthority: unique symbol = Symbol('authority') as typeof kAuthority;
const kSensitiveHeaders: unique symbol = Symbol('sensitiveHeaders') as typeof kSensitiveHeaders;
const kStrictSingleValueFields: unique symbol = Symbol('strictSingleValueFields') as typeof kStrictSingleValueFields;
const kSocket: unique symbol = Symbol('socket') as typeof kSocket;
const kProtocol: unique symbol = Symbol('protocol') as typeof kProtocol;
const kProxySocket: unique symbol = Symbol('proxySocket') as typeof kProxySocket;
const kRequest: unique symbol = Symbol('request') as typeof kRequest;

const HTTP2_HEADER_STATUS = ':status';
const HTTP2_HEADER_METHOD = ':method';
const HTTP2_HEADER_AUTHORITY = ':authority';
const HTTP2_HEADER_SCHEME = ':scheme';
const HTTP2_HEADER_PATH = ':path';
const HTTP2_HEADER_PROTOCOL = ':protocol';
const HTTP2_HEADER_HOST = 'host';

const HTTP2_METHOD_CONNECT = 'CONNECT';
const HTTP2_METHOD_DELETE = 'DELETE';
const HTTP2_METHOD_GET = 'GET';
const HTTP2_METHOD_HEAD = 'HEAD';

const NGHTTP2_SESSION_SERVER = 0;
const NGHTTP2_SESSION_CLIENT = 1;

const MAX_ADDITIONAL_SETTINGS = 10;

const kValidPseudoHeaders: Set<string> = new SafeSet([
  HTTP2_HEADER_STATUS,
  HTTP2_HEADER_METHOD,
  HTTP2_HEADER_AUTHORITY,
  HTTP2_HEADER_SCHEME,
  HTTP2_HEADER_PATH,
  HTTP2_HEADER_PROTOCOL,
]);

const kNoPayloadMethods: Set<string> = new SafeSet([
  HTTP2_METHOD_DELETE,
  HTTP2_METHOD_GET,
  HTTP2_METHOD_HEAD,
]);

function nghttp2ErrorString(code: number): string {
  switch (code) {
    case 0:
      return 'Success';
    case -501:
      return 'Invalid argument';
    case -502:
      return 'Out of buffer space';
    case -503:
      return 'Unsupported SPDY version';
    case -504:
      return 'Operation would block';
    case -505:
      return 'Protocol error';
    case -506:
      return 'Invalid frame octets';
    case -507:
      return 'EOF';
    case -508:
      return 'Data transfer deferred';
    case -509:
      return 'No more Stream ID available';
    case -510:
      return 'Stream was already closed or invalid';
    case -511:
      return 'Stream is closing';
    case -512:
      return 'The transmission is not allowed for this stream';
    case -513:
      return 'Stream ID is invalid';
    case -514:
      return 'Invalid stream state';
    case -515:
      return 'Another DATA frame has already been deferred';
    case -516:
      return 'request HEADERS is not allowed';
    case -517:
      return 'GOAWAY has already been sent';
    case -518:
      return 'Invalid header block';
    case -519:
      return 'Invalid state';
    case -521:
      return 'The user callback function failed due to the temporal error';
    case -522:
      return 'The length of the frame is invalid';
    case -523:
      return 'Header compression/decompression error';
    case -524:
      return 'Flow control error';
    case -525:
      return 'Insufficient buffer size given to function';
    case -526:
      return 'Callback was paused by the application';
    case -527:
      return 'Too many inflight SETTINGS';
    case -528:
      return 'Server push is disabled by peer';
    case -529:
      return 'DATA or HEADERS frame has already been submitted for the stream';
    case -530:
      return 'The current session is closing';
    case -531:
      return 'Invalid HTTP header field was received';
    case -532:
      return 'Violation in HTTP messaging rule';
    case -533:
      return 'Stream was refused';
    case -534:
      return 'Internal error';
    case -535:
      return 'Cancel';
    case -536:
      return 'When a local endpoint expects to receive SETTINGS frame, it receives an other type of frame';
    case -537:
      return 'SETTINGS frame contained more than the maximum allowed entries';
    case -901:
      return 'Out of memory';
    case -902:
      return 'The user callback function failed';
    case -903:
      return 'Received bad client magic byte string';
    case -904:
      return 'Flooding was detected in this HTTP/2 session, and it must be closed';
    case -905:
      return 'Too many CONTINUATION frames following a HEADER frame';
    default:
      return 'Unknown error code';
  }
}

class NghttpError extends Error {
  code: string;
  errno: number;

  constructor(integerCode: number, customErrorCode?: string) {
    super(customErrorCode ? getMessage(customErrorCode, [], null) : nghttp2ErrorString(integerCode));
    this.code = customErrorCode || 'ERR_HTTP2_ERROR';
    this.errno = integerCode;
    this.name = 'Error';
  }

  override toString(): string {
    return `${this.name} [${this.code}]: ${this.message}`;
  }
}

function assertIsObject(value: unknown, name: string, types?: string | string[]): void {
  if (value !== undefined &&
      (value === null || typeof value !== 'object' || ArrayIsArray(value))) {
    throw new ERR_INVALID_ARG_TYPE.HideStackFramesError(name, types || 'Object', value);
  }
}

function assertIsArray(value: unknown, name: string, types?: string | string[]): void {
  if (value !== undefined && (value === null || !ArrayIsArray(value))) {
    throw new ERR_INVALID_ARG_TYPE.HideStackFramesError(name, types || 'Array', value);
  }
}

function assertWithinRange(name: string, value: unknown, min = 0, max = Infinity): void {
  if (value !== undefined &&
      (typeof value !== 'number' || value < min || value > max)) {
    throw new ERR_HTTP2_INVALID_SETTING_VALUE.RangeError.HideStackFramesError(name, value, min, max);
  }
}

function assertValidPseudoHeader(key: string): void {
  if (!kValidPseudoHeaders.has(key)) {
    throw new ERR_HTTP2_INVALID_PSEUDOHEADER.HideStackFramesError(key);
  }
}

function assertValidPseudoHeaderResponse(key: string): void {
  if (key !== HTTP2_HEADER_STATUS) {
    throw new ERR_HTTP2_INVALID_PSEUDOHEADER.HideStackFramesError(key);
  }
}

function assertValidPseudoHeaderTrailer(key: string): void {
  throw new ERR_HTTP2_INVALID_PSEUDOHEADER.HideStackFramesError(key);
}

function sessionName(type: unknown): string {
  switch (type) {
    case NGHTTP2_SESSION_CLIENT:
      return 'client';
    case NGHTTP2_SESSION_SERVER:
      return 'server';
    default:
      return '<invalid>';
  }
}

function getAuthority(headers: Record<string, unknown>): unknown {
  if (headers[HTTP2_HEADER_AUTHORITY] !== undefined)
    return headers[HTTP2_HEADER_AUTHORITY];
  if (headers[HTTP2_HEADER_HOST] !== undefined)
    return headers[HTTP2_HEADER_HOST];
  return undefined;
}

function isPayloadMeaningless(method: string): boolean {
  return kNoPayloadMethods.has(method);
}

const util = {
  assertIsObject,
  assertIsArray,
  assertValidPseudoHeader,
  assertValidPseudoHeaderResponse,
  assertValidPseudoHeaderTrailer,
  assertWithinRange,
  getAuthority,
  isPayloadMeaningless,
  kAuthority,
  kSensitiveHeaders,
  kStrictSingleValueFields,
  kSocket,
  kProtocol,
  kProxySocket,
  kRequest,
  MAX_ADDITIONAL_SETTINGS,
  NghttpError,
  nghttp2ErrorString,
  sessionName,
};

export {
  assertIsObject,
  assertIsArray,
  assertValidPseudoHeader,
  assertValidPseudoHeaderResponse,
  assertValidPseudoHeaderTrailer,
  assertWithinRange,
  getAuthority,
  isPayloadMeaningless,
  kAuthority,
  kSensitiveHeaders,
  kStrictSingleValueFields,
  kSocket,
  kProtocol,
  kProxySocket,
  kRequest,
  MAX_ADDITIONAL_SETTINGS,
  NghttpError,
  nghttp2ErrorString,
  sessionName,
};
export default util;
export { util as 'module.exports' };
