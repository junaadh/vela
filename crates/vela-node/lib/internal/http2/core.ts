// Ported from Node.js v26.12.1, lib/internal/http2/core.js (MIT: see crates/vela-node/LICENSE).
// Node's public `http2` module re-exports this. Framing and HPACK are the Rust
// binding `vela:node/http2`, in the place of `internalBinding('http2')`.

import { Buffer } from 'node:buffer';
import { AsyncResource } from 'node:async_hooks';
import { channel } from 'node:diagnostics_channel';
import EventEmitter, { type EventEmitter as Emitter } from 'node:events';
import fs from 'node:fs';
import net, { Server as NetServer, type Socket as NetSocket, type ServerOptions } from 'node:net';
import { Duplex } from 'node:stream';
import { setTimeout } from 'node:timers';
import tls, { TlsServerClass, type TLSSocketClass, type TLSSocketOptions } from 'node:tls';
import { codes } from 'node:internal/errors';
import { Http2ServerRequest, Http2ServerResponse } from 'node:internal/http2/compat';
import { kSensitiveHeaders, kSocket } from 'node:internal/http2/util';
import {
  http2Close,
  http2Data,
  http2Feed,
  http2Goaway,
  http2Open,
  http2Ping,
  http2Preface,
  http2Pending,
  http2Push,
  http2Request,
  http2Respond,
  http2Rst,
} from 'vela:node/http2';

const {
  ArrayIsArray,
  ArrayPrototypePush,
  JSONParse,
  NumberIsInteger,
  ObjectAssign,
  ObjectCreate,
  ObjectKeys,
  SafeMap,
  Symbol,
} = primordials;

const {
  ERR_HTTP2_INVALID_CONNECTION_HEADERS,
  ERR_HTTP2_NESTED_PUSH,
  ERR_HTTP2_PUSH_DISABLED,
  ERR_INVALID_ARG_TYPE,
  ERR_INVALID_ARG_VALUE,
  ERR_INVALID_HTTP_TOKEN,
  ERR_OUT_OF_RANGE,
} = codes;

const onClientStreamCreatedChannel = channel('http2.client.stream.created');
const onServerStreamCreatedChannel = channel('http2.server.stream.created');
const onServerStreamStartChannel = channel('http2.server.stream.start');

const RST_NAMES = [
  'NGHTTP2_NO_ERROR',
  'NGHTTP2_PROTOCOL_ERROR',
  'NGHTTP2_INTERNAL_ERROR',
  'NGHTTP2_FLOW_CONTROL_ERROR',
  'NGHTTP2_SETTINGS_TIMEOUT',
  'NGHTTP2_STREAM_CLOSED',
  'NGHTTP2_FRAME_SIZE_ERROR',
  'NGHTTP2_REFUSED_STREAM',
  'NGHTTP2_CANCEL',
  'NGHTTP2_COMPRESSION_ERROR',
  'NGHTTP2_CONNECT_ERROR',
  'NGHTTP2_ENHANCE_YOUR_CALM',
  'NGHTTP2_INADEQUATE_SECURITY',
  'NGHTTP2_HTTP_1_1_REQUIRED',
];

const HTTP_TOKEN = /^[!#$%&'*+\-.^_`|~0-9A-Za-z]+$/;
const UINT32 = 4294967296;
const MAX_INITIAL_WINDOW = 2147483647;

interface CodedError extends Error {
  code: string;
}

function coded(Ctor: new (message: string) => Error, code: string, message: string): CodedError {
  const err = new Ctor(message) as CodedError;
  err.code = code;
  return err;
}

interface H2Event {
  t: string;
  id?: number;
  parent?: number;
  end?: boolean;
  code?: number;
  last?: number;
  d?: string;
  h?: Array<[string, string]>;
}

interface H2Outcome {
  w: string;
  e: H2Event[];
  id?: number;
  err?: string;
}

type HeaderValue = string | number | string[];
export type HeaderObject = Record<string, string | number | string[]>;

interface Settings {
  headerTableSize?: number;
  enablePush?: boolean;
  initialWindowSize?: number;
  maxFrameSize?: number;
  maxConcurrentStreams?: number;
  maxHeaderSize?: number;
  maxHeaderListSize?: number;
  enableConnectProtocol?: boolean;
  customSettings?: Record<string, number>;
}

interface IndexedBytes {
  readonly length: number;
  [index: number]: number;
}

const constants = {
  NGHTTP2_SESSION_SERVER: 0,
  NGHTTP2_SESSION_CLIENT: 1,
  NGHTTP2_STREAM_STATE_IDLE: 1,
  NGHTTP2_STREAM_STATE_OPEN: 2,
  NGHTTP2_STREAM_STATE_RESERVED_LOCAL: 3,
  NGHTTP2_STREAM_STATE_RESERVED_REMOTE: 4,
  NGHTTP2_STREAM_STATE_HALF_CLOSED_LOCAL: 5,
  NGHTTP2_STREAM_STATE_HALF_CLOSED_REMOTE: 6,
  NGHTTP2_STREAM_STATE_CLOSED: 7,
  NGHTTP2_NO_ERROR: 0,
  NGHTTP2_PROTOCOL_ERROR: 1,
  NGHTTP2_INTERNAL_ERROR: 2,
  NGHTTP2_FLOW_CONTROL_ERROR: 3,
  NGHTTP2_SETTINGS_TIMEOUT: 4,
  NGHTTP2_STREAM_CLOSED: 5,
  NGHTTP2_FRAME_SIZE_ERROR: 6,
  NGHTTP2_REFUSED_STREAM: 7,
  NGHTTP2_CANCEL: 8,
  NGHTTP2_COMPRESSION_ERROR: 9,
  NGHTTP2_CONNECT_ERROR: 10,
  NGHTTP2_ENHANCE_YOUR_CALM: 11,
  NGHTTP2_INADEQUATE_SECURITY: 12,
  NGHTTP2_HTTP_1_1_REQUIRED: 13,
  NGHTTP2_HCAT_REQUEST: 0,
  NGHTTP2_HCAT_RESPONSE: 1,
  NGHTTP2_HCAT_PUSH_RESPONSE: 2,
  NGHTTP2_HCAT_HEADERS: 3,
  NGHTTP2_NV_FLAG_NONE: 0,
  NGHTTP2_NV_FLAG_NO_INDEX: 1,
  NGHTTP2_ERR_DEFERRED: -508,
  NGHTTP2_ERR_NOMEM: -901,
  NGHTTP2_ERR_STREAM_ID_NOT_AVAILABLE: -509,
  NGHTTP2_ERR_INVALID_ARGUMENT: -501,
  NGHTTP2_ERR_STREAM_CLOSED: -510,
  NGHTTP2_ERR_FRAME_SIZE_ERROR: -522,
  NGHTTP2_FLAG_NONE: 0,
  NGHTTP2_FLAG_END_STREAM: 1,
  NGHTTP2_FLAG_END_HEADERS: 4,
  NGHTTP2_FLAG_ACK: 1,
  NGHTTP2_FLAG_PADDED: 8,
  NGHTTP2_FLAG_PRIORITY: 32,
  DEFAULT_SETTINGS_HEADER_TABLE_SIZE: 4096,
  DEFAULT_SETTINGS_ENABLE_PUSH: 1,
  DEFAULT_SETTINGS_MAX_CONCURRENT_STREAMS: 4294967295,
  DEFAULT_SETTINGS_INITIAL_WINDOW_SIZE: 65535,
  DEFAULT_SETTINGS_MAX_FRAME_SIZE: 16384,
  DEFAULT_SETTINGS_MAX_HEADER_LIST_SIZE: 65535,
  DEFAULT_SETTINGS_ENABLE_CONNECT_PROTOCOL: 0,
  MAX_MAX_FRAME_SIZE: 16777215,
  MIN_MAX_FRAME_SIZE: 16384,
  MAX_INITIAL_WINDOW_SIZE: 2147483647,
  NGHTTP2_SETTINGS_HEADER_TABLE_SIZE: 1,
  NGHTTP2_SETTINGS_ENABLE_PUSH: 2,
  NGHTTP2_SETTINGS_MAX_CONCURRENT_STREAMS: 3,
  NGHTTP2_SETTINGS_INITIAL_WINDOW_SIZE: 4,
  NGHTTP2_SETTINGS_MAX_FRAME_SIZE: 5,
  NGHTTP2_SETTINGS_MAX_HEADER_LIST_SIZE: 6,
  NGHTTP2_SETTINGS_ENABLE_CONNECT_PROTOCOL: 8,
  PADDING_STRATEGY_NONE: 0,
  PADDING_STRATEGY_ALIGNED: 1,
  PADDING_STRATEGY_MAX: 2,
  PADDING_STRATEGY_CALLBACK: 1,
  NGHTTP2_DEFAULT_WEIGHT: 16,
  HTTP2_HEADER_STATUS: ':status',
  HTTP2_HEADER_METHOD: ':method',
  HTTP2_HEADER_AUTHORITY: ':authority',
  HTTP2_HEADER_SCHEME: ':scheme',
  HTTP2_HEADER_PATH: ':path',
  HTTP2_HEADER_PROTOCOL: ':protocol',
  HTTP2_HEADER_ACCEPT_CHARSET: 'accept-charset',
  HTTP2_HEADER_ACCEPT_ENCODING: 'accept-encoding',
  HTTP2_HEADER_ACCEPT_LANGUAGE: 'accept-language',
  HTTP2_HEADER_ACCEPT_RANGES: 'accept-ranges',
  HTTP2_HEADER_ACCEPT: 'accept',
  HTTP2_HEADER_ACCESS_CONTROL_ALLOW_CREDENTIALS: 'access-control-allow-credentials',
  HTTP2_HEADER_ACCESS_CONTROL_ALLOW_HEADERS: 'access-control-allow-headers',
  HTTP2_HEADER_ACCESS_CONTROL_ALLOW_METHODS: 'access-control-allow-methods',
  HTTP2_HEADER_ACCESS_CONTROL_ALLOW_ORIGIN: 'access-control-allow-origin',
  HTTP2_HEADER_ACCESS_CONTROL_EXPOSE_HEADERS: 'access-control-expose-headers',
  HTTP2_HEADER_ACCESS_CONTROL_MAX_AGE: 'access-control-max-age',
  HTTP2_HEADER_ACCESS_CONTROL_REQUEST_HEADERS: 'access-control-request-headers',
  HTTP2_HEADER_ACCESS_CONTROL_REQUEST_METHOD: 'access-control-request-method',
  HTTP2_HEADER_AGE: 'age',
  HTTP2_HEADER_ALLOW: 'allow',
  HTTP2_HEADER_AUTHORIZATION: 'authorization',
  HTTP2_HEADER_CACHE_CONTROL: 'cache-control',
  HTTP2_HEADER_CONNECTION: 'connection',
  HTTP2_HEADER_CONTENT_DISPOSITION: 'content-disposition',
  HTTP2_HEADER_CONTENT_ENCODING: 'content-encoding',
  HTTP2_HEADER_CONTENT_LANGUAGE: 'content-language',
  HTTP2_HEADER_CONTENT_LENGTH: 'content-length',
  HTTP2_HEADER_CONTENT_LOCATION: 'content-location',
  HTTP2_HEADER_CONTENT_MD5: 'content-md5',
  HTTP2_HEADER_CONTENT_RANGE: 'content-range',
  HTTP2_HEADER_CONTENT_TYPE: 'content-type',
  HTTP2_HEADER_COOKIE: 'cookie',
  HTTP2_HEADER_DATE: 'date',
  HTTP2_HEADER_DNT: 'dnt',
  HTTP2_HEADER_ETAG: 'etag',
  HTTP2_HEADER_EXPECT: 'expect',
  HTTP2_HEADER_EXPIRES: 'expires',
  HTTP2_HEADER_FORWARDED: 'forwarded',
  HTTP2_HEADER_FROM: 'from',
  HTTP2_HEADER_HOST: 'host',
  HTTP2_HEADER_IF_MATCH: 'if-match',
  HTTP2_HEADER_IF_MODIFIED_SINCE: 'if-modified-since',
  HTTP2_HEADER_IF_NONE_MATCH: 'if-none-match',
  HTTP2_HEADER_IF_RANGE: 'if-range',
  HTTP2_HEADER_IF_UNMODIFIED_SINCE: 'if-unmodified-since',
  HTTP2_HEADER_KEEP_ALIVE: 'keep-alive',
  HTTP2_HEADER_LAST_MODIFIED: 'last-modified',
  HTTP2_HEADER_LINK: 'link',
  HTTP2_HEADER_LOCATION: 'location',
  HTTP2_HEADER_MAX_FORWARDS: 'max-forwards',
  HTTP2_HEADER_ORIGIN: 'origin',
  HTTP2_HEADER_PREFER: 'prefer',
  HTTP2_HEADER_PRIORITY: 'priority',
  HTTP2_HEADER_PROXY_AUTHENTICATE: 'proxy-authenticate',
  HTTP2_HEADER_PROXY_AUTHORIZATION: 'proxy-authorization',
  HTTP2_HEADER_PROXY_CONNECTION: 'proxy-connection',
  HTTP2_HEADER_PURPOSE: 'purpose',
  HTTP2_HEADER_RANGE: 'range',
  HTTP2_HEADER_REFERER: 'referer',
  HTTP2_HEADER_REFRESH: 'refresh',
  HTTP2_HEADER_RETRY_AFTER: 'retry-after',
  HTTP2_HEADER_SERVER: 'server',
  HTTP2_HEADER_SET_COOKIE: 'set-cookie',
  HTTP2_HEADER_STRICT_TRANSPORT_SECURITY: 'strict-transport-security',
  HTTP2_HEADER_TE: 'te',
  HTTP2_HEADER_TIMING_ALLOW_ORIGIN: 'timing-allow-origin',
  HTTP2_HEADER_TK: 'tk',
  HTTP2_HEADER_TRAILER: 'trailer',
  HTTP2_HEADER_TRANSFER_ENCODING: 'transfer-encoding',
  HTTP2_HEADER_UPGRADE: 'upgrade',
  HTTP2_HEADER_UPGRADE_INSECURE_REQUESTS: 'upgrade-insecure-requests',
  HTTP2_HEADER_USER_AGENT: 'user-agent',
  HTTP2_HEADER_VARY: 'vary',
  HTTP2_HEADER_VIA: 'via',
  HTTP2_HEADER_WARNING: 'warning',
  HTTP2_HEADER_WWW_AUTHENTICATE: 'www-authenticate',
  HTTP2_HEADER_X_CONTENT_TYPE_OPTIONS: 'x-content-type-options',
  HTTP2_HEADER_X_FORWARDED_FOR: 'x-forwarded-for',
  HTTP2_HEADER_X_FRAME_OPTIONS: 'x-frame-options',
  HTTP2_HEADER_X_XSS_PROTECTION: 'x-xss-protection',
  HTTP2_HEADER_ALT_SVC: 'alt-svc',
  HTTP2_HEADER_CONTENT_SECURITY_POLICY: 'content-security-policy',
  HTTP2_HEADER_EARLY_DATA: 'early-data',
  HTTP2_HEADER_EXPECT_CT: 'expect-ct',
  HTTP2_HEADER_HTTP2_SETTINGS: 'http2-settings',
  HTTP2_METHOD_GET: 'GET',
  HTTP2_METHOD_HEAD: 'HEAD',
  HTTP2_METHOD_POST: 'POST',
  HTTP2_METHOD_PUT: 'PUT',
  HTTP2_METHOD_DELETE: 'DELETE',
  HTTP2_METHOD_CONNECT: 'CONNECT',
  HTTP2_METHOD_OPTIONS: 'OPTIONS',
  HTTP2_METHOD_TRACE: 'TRACE',
  HTTP2_METHOD_PATCH: 'PATCH',
  HTTP_STATUS_CONTINUE: 100,
  HTTP_STATUS_SWITCHING_PROTOCOLS: 101,
  HTTP_STATUS_PROCESSING: 102,
  HTTP_STATUS_EARLY_HINTS: 103,
  HTTP_STATUS_OK: 200,
  HTTP_STATUS_CREATED: 201,
  HTTP_STATUS_ACCEPTED: 202,
  HTTP_STATUS_NON_AUTHORITATIVE_INFORMATION: 203,
  HTTP_STATUS_NO_CONTENT: 204,
  HTTP_STATUS_RESET_CONTENT: 205,
  HTTP_STATUS_PARTIAL_CONTENT: 206,
  HTTP_STATUS_MULTI_STATUS: 207,
  HTTP_STATUS_ALREADY_REPORTED: 208,
  HTTP_STATUS_IM_USED: 226,
  HTTP_STATUS_MULTIPLE_CHOICES: 300,
  HTTP_STATUS_MOVED_PERMANENTLY: 301,
  HTTP_STATUS_FOUND: 302,
  HTTP_STATUS_SEE_OTHER: 303,
  HTTP_STATUS_NOT_MODIFIED: 304,
  HTTP_STATUS_USE_PROXY: 305,
  HTTP_STATUS_TEMPORARY_REDIRECT: 307,
  HTTP_STATUS_PERMANENT_REDIRECT: 308,
  HTTP_STATUS_BAD_REQUEST: 400,
  HTTP_STATUS_UNAUTHORIZED: 401,
  HTTP_STATUS_PAYMENT_REQUIRED: 402,
  HTTP_STATUS_FORBIDDEN: 403,
  HTTP_STATUS_NOT_FOUND: 404,
  HTTP_STATUS_METHOD_NOT_ALLOWED: 405,
  HTTP_STATUS_NOT_ACCEPTABLE: 406,
  HTTP_STATUS_PROXY_AUTHENTICATION_REQUIRED: 407,
  HTTP_STATUS_REQUEST_TIMEOUT: 408,
  HTTP_STATUS_CONFLICT: 409,
  HTTP_STATUS_GONE: 410,
  HTTP_STATUS_LENGTH_REQUIRED: 411,
  HTTP_STATUS_PRECONDITION_FAILED: 412,
  HTTP_STATUS_PAYLOAD_TOO_LARGE: 413,
  HTTP_STATUS_URI_TOO_LONG: 414,
  HTTP_STATUS_UNSUPPORTED_MEDIA_TYPE: 415,
  HTTP_STATUS_RANGE_NOT_SATISFIABLE: 416,
  HTTP_STATUS_EXPECTATION_FAILED: 417,
  HTTP_STATUS_TEAPOT: 418,
  HTTP_STATUS_MISDIRECTED_REQUEST: 421,
  HTTP_STATUS_UNPROCESSABLE_ENTITY: 422,
  HTTP_STATUS_LOCKED: 423,
  HTTP_STATUS_FAILED_DEPENDENCY: 424,
  HTTP_STATUS_TOO_EARLY: 425,
  HTTP_STATUS_UPGRADE_REQUIRED: 426,
  HTTP_STATUS_PRECONDITION_REQUIRED: 428,
  HTTP_STATUS_TOO_MANY_REQUESTS: 429,
  HTTP_STATUS_REQUEST_HEADER_FIELDS_TOO_LARGE: 431,
  HTTP_STATUS_UNAVAILABLE_FOR_LEGAL_REASONS: 451,
  HTTP_STATUS_INTERNAL_SERVER_ERROR: 500,
  HTTP_STATUS_NOT_IMPLEMENTED: 501,
  HTTP_STATUS_BAD_GATEWAY: 502,
  HTTP_STATUS_SERVICE_UNAVAILABLE: 503,
  HTTP_STATUS_GATEWAY_TIMEOUT: 504,
  HTTP_STATUS_HTTP_VERSION_NOT_SUPPORTED: 505,
  HTTP_STATUS_VARIANT_ALSO_NEGOTIATES: 506,
  HTTP_STATUS_INSUFFICIENT_STORAGE: 507,
  HTTP_STATUS_LOOP_DETECTED: 508,
  HTTP_STATUS_BANDWIDTH_LIMIT_EXCEEDED: 509,
  HTTP_STATUS_NOT_EXTENDED: 510,
  HTTP_STATUS_NETWORK_AUTHENTICATION_REQUIRED: 511,
};

function getDefaultSettings(): Settings {
  return {
    headerTableSize: 4096,
    enablePush: true,
    initialWindowSize: 65535,
    maxFrameSize: 16384,
    maxConcurrentStreams: 4294967295,
    maxHeaderSize: 65535,
    maxHeaderListSize: 65535,
    enableConnectProtocol: false,
  };
}

function invalidSetting(name: string, value: unknown, range: boolean): never {
  const Ctor = range ? RangeError : TypeError;
  throw coded(Ctor, 'ERR_HTTP2_INVALID_SETTING_VALUE', `Invalid value for setting "${name}": ${String(value)}`);
}

function checkUint32(name: string, value: number, max: number): void {
  if (!NumberIsInteger(value) || value < 0 || value > max) {
    invalidSetting(name, value, true);
  }
}

function assertBoolSetting(name: string, value: unknown): boolean {
  if (typeof value !== 'boolean') invalidSetting(name, value, false);
  return value;
}

function ignoreOutcome(): void {}

export function getPackedSettings(settings?: Settings): Buffer {
  if (settings === undefined) return Buffer.alloc(0);
  const defaults = getDefaultSettings();
  if (settings.headerTableSize !== undefined) checkUint32('headerTableSize', settings.headerTableSize, UINT32 - 1);
  if (settings.initialWindowSize !== undefined) checkUint32('initialWindowSize', settings.initialWindowSize, MAX_INITIAL_WINDOW);
  if (settings.maxFrameSize !== undefined && (!NumberIsInteger(settings.maxFrameSize) || settings.maxFrameSize < 16384 || settings.maxFrameSize > 16777215)) {
    invalidSetting('maxFrameSize', settings.maxFrameSize, true);
  }
  if (settings.maxConcurrentStreams !== undefined) checkUint32('maxConcurrentStreams', settings.maxConcurrentStreams, UINT32 - 1);
  if (settings.maxHeaderListSize !== undefined) checkUint32('maxHeaderListSize', settings.maxHeaderListSize, UINT32 - 1);
  if (settings.maxHeaderSize !== undefined) checkUint32('maxHeaderSize', settings.maxHeaderSize, UINT32 - 1);
  const headerTableSize = settings.headerTableSize ?? defaults.headerTableSize ?? 4096;
  const initialWindowSize = settings.initialWindowSize ?? defaults.initialWindowSize ?? 65535;
  const maxFrameSize = settings.maxFrameSize ?? defaults.maxFrameSize ?? 16384;
  const maxConcurrentStreams = settings.maxConcurrentStreams ?? defaults.maxConcurrentStreams ?? 4294967295;
  const maxHeaderListSize = settings.maxHeaderListSize ?? settings.maxHeaderSize ?? defaults.maxHeaderListSize ?? 65535;
  const enablePush = settings.enablePush === undefined ? defaults.enablePush !== false : assertBoolSetting('enablePush', settings.enablePush);
  const enableConnectProtocol = settings.enableConnectProtocol === undefined
    ? defaults.enableConnectProtocol === true
    : assertBoolSetting('enableConnectProtocol', settings.enableConnectProtocol);

  const pairs: Array<[number, number]> = [
    [1, headerTableSize],
    [2, enablePush ? 1 : 0],
    [3, maxConcurrentStreams],
    [4, initialWindowSize],
    [5, maxFrameSize],
    [6, maxHeaderListSize],
    [8, enableConnectProtocol ? 1 : 0],
  ];
  const custom = settings.customSettings;
  if (custom !== undefined) {
    const keys = ObjectKeys(custom);
    if (keys.length > 10) {
      throw coded(Error, 'ERR_HTTP2_TOO_MANY_CUSTOM_SETTINGS', 'Number of custom settings exceeds 10');
    }
    const ids: number[] = [];
    for (let i = 0; i < keys.length; i++) {
      const key = keys[i];
      if (!/^\d+$/.test(key)) invalidSetting('customSettings', key, true);
      const id = Number(key);
      if (id > 65535) invalidSetting('customSettings', key, true);
      const value = custom[key];
      checkUint32('customSettings', value, UINT32 - 1);
      ArrayPrototypePush(ids, id);
    }
    ids.sort((a, b) => a - b);
    for (let i = 0; i < ids.length; i++) {
      const id = ids[i];
      ArrayPrototypePush(pairs, [id, custom[String(id)]]);
    }
  }
  const buf = Buffer.allocUnsafe(pairs.length * 6);
  for (let i = 0; i < pairs.length; i++) {
    const [id, value] = pairs[i];
    buf.writeUInt16BE(id, i * 6);
    buf.writeUInt32BE(value, i * 6 + 2);
  }
  return buf;
}

function packedAt(buf: IndexedBytes, index: number): number {
  return buf[index];
}

function isPackedBuf(buf: unknown): buf is IndexedBytes {
  if (Buffer.isBuffer(buf)) return true;
  if (!ArrayBuffer.isView(buf) || buf instanceof DataView) return false;
  return !(buf instanceof BigInt64Array) && !(buf instanceof BigUint64Array);
}

function validateUnpacked(settings: Settings): void {
  if (settings.headerTableSize !== undefined) checkUint32('headerTableSize', settings.headerTableSize, UINT32 - 1);
  if (settings.initialWindowSize !== undefined) checkUint32('initialWindowSize', settings.initialWindowSize, MAX_INITIAL_WINDOW);
  if (
    settings.maxFrameSize !== undefined
    && (!NumberIsInteger(settings.maxFrameSize) || settings.maxFrameSize < 16384 || settings.maxFrameSize > 16777215)
  ) {
    invalidSetting('maxFrameSize', settings.maxFrameSize, true);
  }
  if (settings.maxConcurrentStreams !== undefined) checkUint32('maxConcurrentStreams', settings.maxConcurrentStreams, UINT32 - 1);
  if (settings.maxHeaderListSize !== undefined) checkUint32('maxHeaderListSize', settings.maxHeaderListSize, UINT32 - 1);
  if (settings.maxHeaderSize !== undefined) checkUint32('maxHeaderSize', settings.maxHeaderSize, UINT32 - 1);
  if (settings.enablePush !== undefined && typeof settings.enablePush !== 'boolean') {
    invalidSetting('enablePush', settings.enablePush, false);
  }
  if (settings.enableConnectProtocol !== undefined && typeof settings.enableConnectProtocol !== 'boolean') {
    invalidSetting('enableConnectProtocol', settings.enableConnectProtocol, false);
  }
}

export function getUnpackedSettings(buf: unknown, options?: { validate?: boolean } | null): Settings {
  if (!isPackedBuf(buf)) {
    throw new ERR_INVALID_ARG_TYPE('buf', ['Buffer', 'TypedArray'], buf);
  }
  if (buf.length % 6 !== 0) {
    throw coded(RangeError, 'ERR_HTTP2_INVALID_PACKED_SETTINGS_LENGTH', 'Packed settings length must be a multiple of six');
  }
  const settings: Settings = {};
  const custom: Record<string, number> = {};
  let customCount = 0;
  for (let i = 0; i < buf.length; i += 6) {
    const id = (packedAt(buf, i) << 8) | packedAt(buf, i + 1);
    const value = (
      packedAt(buf, i + 2) * 16777216
      + packedAt(buf, i + 3) * 65536
      + packedAt(buf, i + 4) * 256
      + packedAt(buf, i + 5)
    ) >>> 0;
    switch (id) {
      case 1: settings.headerTableSize = value; break;
      case 2: settings.enablePush = value !== 0; break;
      case 3: settings.maxConcurrentStreams = value; break;
      case 4: settings.initialWindowSize = value; break;
      case 5: settings.maxFrameSize = value; break;
      case 6:
        settings.maxHeaderListSize = value;
        settings.maxHeaderSize = value;
        break;
      case 8: settings.enableConnectProtocol = value !== 0; break;
      default:
        custom[String(id)] = value;
        customCount++;
        break;
    }
  }
  if (customCount > 0) settings.customSettings = custom;
  if (options != null && options.validate === true) validateUnpacked(settings);
  return settings;
}

function numsToBuffer(bytes: number[]): Buffer {
  const u8 = new Uint8Array(bytes.length);
  for (let i = 0; i < bytes.length; i++) u8[i] = bytes[i];
  return Buffer.from(u8.buffer, u8.byteOffset, u8.byteLength);
}

function bufToNums(buf: Buffer): number[] {
  const out: number[] = [];
  for (let i = 0; i < buf.length; i++) ArrayPrototypePush(out, buf[i]);
  return out;
}

function headerObject(pairs: Array<[string, string]>): HeaderObject {
  const headers: HeaderObject = ObjectCreate(null);
  for (let i = 0; i < pairs.length; i++) {
    const name = pairs[i][0];
    const value = pairs[i][1];
    if (name === ':status') {
      headers[name] = Number(value);
      continue;
    }
    const prev = headers[name];
    if (typeof prev === 'string') headers[name] = [prev, value];
    else if (ArrayIsArray(prev)) ArrayPrototypePush(prev, value);
    else headers[name] = value;
  }
  return headers;
}

function channelHeaders(pairs: Array<[string, string]>): HeaderObject {
  const headers = headerObject(pairs) as HeaderObject & Record<symbol, string[]>;
  headers[kSensitiveHeaders] = [];
  return headers;
}

function illegalConnectionHeader(name: string, value: string): boolean {
  switch (name) {
    case 'connection':
    case 'upgrade':
    case 'http2-settings':
    case 'keep-alive':
    case 'proxy-connection':
    case 'transfer-encoding':
      return true;
    case 'te':
      return value !== 'trailers';
    default:
      return false;
  }
}

function appendHeader(
  names: string[],
  values: string[],
  object: HeaderObject,
  key: string,
  value: unknown,
  checkConnection: boolean,
): void {
  if (value === undefined) return;
  const name = key.startsWith(':') ? key.toLowerCase() : key;
  const wire = name.toLowerCase();
  if (!wire.startsWith(':') && !HTTP_TOKEN.test(wire)) {
    throw new ERR_INVALID_HTTP_TOKEN('Header name', name);
  }
  if (ArrayIsArray(value)) {
    const copy: string[] = [];
    for (let i = 0; i < value.length; i++) {
      const item = String(value[i]);
      if (checkConnection && illegalConnectionHeader(wire, item)) {
        throw new ERR_HTTP2_INVALID_CONNECTION_HEADERS(wire);
      }
      ArrayPrototypePush(names, wire);
      ArrayPrototypePush(values, item);
      ArrayPrototypePush(copy, item);
    }
    object[name] = copy;
    return;
  }
  const text = String(value);
  if (checkConnection && !wire.startsWith(':') && illegalConnectionHeader(wire, text)) {
    throw new ERR_HTTP2_INVALID_CONNECTION_HEADERS(wire);
  }
  ArrayPrototypePush(names, wire);
  ArrayPrototypePush(values, text);
  object[name] = wire === ':status' ? Number(text) : text;
}

function fillHeaders(
  source: HeaderObject | readonly string[] | undefined,
  defaults: Array<[string, string]>,
  checkConnection: boolean,
): { names: string[]; values: string[]; object: HeaderObject } {
  const names: string[] = [];
  const values: string[] = [];
  const object: HeaderObject = ObjectCreate(null);
  const present = new SafeMap<string, true>();
  const entries: Array<[string, unknown]> = [];
  if (source !== undefined && ArrayIsArray(source)) {
    for (let i = 0; i + 1 < source.length; i += 2) {
      ArrayPrototypePush(entries, [String(source[i]), source[i + 1]]);
    }
  } else if (source !== undefined) {
    const object = source as HeaderObject;
    const keys = ObjectKeys(object);
    for (let i = 0; i < keys.length; i++) {
      ArrayPrototypePush(entries, [keys[i], object[keys[i]]]);
    }
  }
  for (let i = 0; i < entries.length; i++) {
    present.set(entries[i][0].toLowerCase(), true);
  }
  for (let i = 0; i < defaults.length; i++) {
    if (present.has(defaults[i][0])) continue;
    ArrayPrototypePush(entries, [defaults[i][0], defaults[i][1]]);
  }
  // HTTP/2 requires pseudo-headers before regular headers. Keep each group's order.
  for (let pass = 0; pass < 2; pass++) {
    for (let i = 0; i < entries.length; i++) {
      const pseudo = entries[i][0].startsWith(':');
      if (pass === 0 ? pseudo : !pseudo) {
        appendHeader(names, values, object, entries[i][0], entries[i][1], checkConnection && pass === 1);
      }
    }
  }
  return { names, values, object };
}

function chunkToBuffer(chunk: unknown, encoding: string): Buffer {
  if (typeof chunk === 'string') {
    if (
      encoding === 'hex' || encoding === 'base64' || encoding === 'base64url'
      || encoding === 'latin1' || encoding === 'ascii' || encoding === 'utf16le' || encoding === 'ucs2'
    ) {
      return Buffer.from(chunk, encoding);
    }
    return Buffer.from(chunk);
  }
  if (Buffer.isBuffer(chunk)) return chunk;
  if (ArrayBuffer.isView(chunk)) {
    return Buffer.from(chunk.buffer, chunk.byteOffset, chunk.byteLength);
  }
  throw new ERR_INVALID_ARG_TYPE('chunk', ['string', 'Buffer', 'TypedArray', 'DataView'], chunk);
}

interface PingWait {
  cb?: (err: Error | null, duration?: number, payload?: Buffer) => void;
  at: number;
  resource: AsyncResource;
  payload: Buffer;
}

class Http2Session extends EventEmitter {
  socket: NetSocket;
  readonly [kSocket]: NetSocket;
  #id: number;
  #server: boolean;
  #scheme: string;
  #authority: string;
  #started = false;
  /** Whether `close` was called, and whether the other end sent GOAWAY. */
  #leaving = false;
  #left = false;
  #closed = false;
  #connected = false;
  #queue: Buffer[] = [];
  #streams = new SafeMap<number, Http2Stream>();
  #maxPings: number;
  #pingWait = new SafeMap<string, PingWait[]>();
  #pingCount = 0;
  #localWindow = 65535;
  #effectiveLocal = 65535;
  #localSettings: Settings;
  #remoteSettings: Settings;

  constructor(
    socket: NetSocket,
    server: boolean,
    scheme: string,
    authority: string,
    maxPings: number,
    settings?: Settings,
  ) {
    super();
    this.socket = socket;
    this[kSocket] = socket;
    this.#server = server;
    this.#scheme = scheme;
    this.#authority = authority;
    this.#maxPings = maxPings;
    this.#localSettings = settings === undefined ? getDefaultSettings() : ObjectAssign(getDefaultSettings(), settings);
    this.#remoteSettings = getDefaultSettings();
    this.#id = http2Open(server);
    socket.on('data', (chunk: unknown) => {
      if (this.#closed) return;
      const buf = chunkToBuffer(chunk, 'utf8');
      this.#apply(http2Feed(this.#id, buf));
    });
    socket.on('error', (err: Error & { code?: string }) => {
      // The other end is within its rights to do so once it, or this end, said goodbye.
      if (this.#closed || (this.#leaving && !this.#hasOpenStreams()) || (this.#left && err.code === 'ECONNRESET')) return;
      this.emit('error', err);
    });
    socket.on('end', () => {
      this.#finish();
    });
    socket.on('close', () => {
      this.#finish();
    });
  }

  #hasOpenStreams(): boolean {
    for (const stream of this.#streams.values()) {
      if (!stream.destroyed && !(stream.readableEnded && stream.writableEnded)) return true;
    }
    return false;
  }

  get closed(): boolean {
    return this.#closed;
  }

  get destroyed(): boolean {
    return this.#closed;
  }

  get state(): { effectiveLocalWindowSize: number; localWindowSize: number; remoteWindowSize: number } {
    return {
      effectiveLocalWindowSize: this.#effectiveLocal,
      localWindowSize: this.#localWindow,
      remoteWindowSize: 65535,
    };
  }

  setLocalWindowSize(windowSize: unknown): void {
    if (typeof windowSize !== 'number') {
      throw new ERR_INVALID_ARG_TYPE('windowSize', 'number', windowSize);
    }
    if (!NumberIsInteger(windowSize) || windowSize < 0 || windowSize > MAX_INITIAL_WINDOW) {
      throw new ERR_OUT_OF_RANGE('windowSize', '>= 0 && <= 2147483647', windowSize);
    }
    if (windowSize > this.#localWindow) this.#localWindow = windowSize;
    this.#effectiveLocal = windowSize;
  }

  // A stream outlives its finished session until the socket closes: what it still sends
  // goes nowhere.
  rst(stream: number, code: number): void {
    if (this.#closed) return;
    this.#apply(http2Rst(this.#id, stream, code));
  }

  pending(stream: number): boolean {
    return !this.#closed && http2Pending(this.#id, stream);
  }

  start(): void {
    if (this.#started) return;
    this.#started = true;
    const preface = http2Preface(this.#id, getPackedSettings(this.#localSettings));
    this.#write(Buffer.from(preface.buffer, preface.byteOffset, preface.byteLength));
    const queued = this.#queue;
    this.#queue = [];
    for (let i = 0; i < queued.length; i++) this.#write(queued[i]);
  }

  #write(buf: Buffer): void {
    if (this.#closed || this.socket.destroyed || this.socket.writableEnded) return;
    if (!this.#started) {
      ArrayPrototypePush(this.#queue, buf);
      return;
    }
    // Node's session writes to the handle, and a write that fails is no error: reading tells
    // that the connection broke.
    const handle = this.socket._handle;
    if (handle) {
      const req = handle.writeBuffer(null, buf);
      if (typeof req === 'object') req.oncomplete = ignoreOutcome;
    } else this.socket.write(buf);
  }

  #apply(raw: string): number | undefined {
    const outcome = JSONParse(raw) as H2Outcome;
    if (outcome.w.length > 0) this.#write(Buffer.from(outcome.w, 'base64'));
    if (outcome.err !== undefined) {
      this.emit('error', coded(Error, 'ERR_HTTP2_ERROR', outcome.err));
    }
    const events = outcome.e;
    for (let i = 0; i < events.length; i++) this.#onEvent(events[i]);
    return outcome.id;
  }

  #onEvent(ev: H2Event): void {
    if (ev.t === 'settings') {
      if (ev.d !== undefined) {
        const unpacked = getUnpackedSettings(Buffer.from(ev.d, 'base64'));
        ObjectAssign(this.#remoteSettings, unpacked);
        this.emit('remoteSettings', this.#remoteSettings);
      }
      if (!this.#connected) {
        this.#connected = true;
        this.emit('connect', this);
      }
    }
    if (ev.t === 'ping') {
      const payload = ev.d === undefined ? Buffer.alloc(8) : Buffer.from(ev.d, 'base64');
      this.emit('ping', payload);
    }
    if (ev.t === 'ping_ack' && ev.d !== undefined) this.#ackPing(ev.d);
    if (ev.t === 'goaway') {
      this.#left = true;
      this.emit('goaway', ev.code ?? 0, ev.last ?? 0);
      this.#finish();
    }
    if (ev.t === 'rst' && ev.id !== undefined) {
      const stream = this.#streams.get(ev.id);
      const code = ev.code ?? 0;
      if (code === 0) {
        stream?.endReadable();
        if (stream !== undefined && !stream.readableEnded) {
          stream.once('end', () => {
            if (!stream.destroyed) stream.destroy();
          });
          stream.resume();
        } else {
          stream?.destroy();
        }
      } else if (stream !== undefined && stream.endStreamReceived) {
        // END_STREAM already closed the readable side. A later RST, including
        // the INTERNAL_ERROR from a write after end, does not undo that.
        stream.endReadable();
        if (!stream.destroyed) stream.destroy();
      } else {
        const name = RST_NAMES[code] ?? `NGHTTP2_${code}`;
        stream?.destroy(coded(Error, 'ERR_HTTP2_STREAM_ERROR', `Stream closed with error code ${name}`));
        stream?.close();
      }
    }
    if (ev.t === 'push' && ev.id !== undefined && ev.h !== undefined) {
      const stream = this.#takeStream(ev.id);
      stream.pushed = true;
      const headers = headerObject(ev.h);
      if (onClientStreamCreatedChannel.hasSubscribers) {
        onClientStreamCreatedChannel.publish({ stream, headers: channelHeaders(ev.h) });
      }
      // The promised request is already on the wire. Close the writable side so
      // the pushed stream can close once the response ends.
      stream.end();
      this.emit('stream', stream, headers, 0);
    }
    if ((ev.t === 'headers' || ev.t === 'data') && ev.id !== undefined) {
      const stream = this.#takeStream(ev.id);
      if (ev.t === 'headers' && ev.h !== undefined) {
        const headers = headerObject(ev.h);
        const status = headers[':status'];
        const informational = typeof status === 'number' && status >= 100 && status < 200;
        if (!stream.sawHeaders) stream.incoming = ev.h;
        const flags = ev.end === true ? 5 : 4;
        if (!this.#server && informational) {
          stream.emit('headers', headers, flags);
        } else if (!this.#server && stream.sawHeaders) {
          stream.emit('trailers', headers, flags);
        } else if (!this.#server && stream.pushed && !stream.sawHeaders) {
          stream.sawHeaders = true;
          stream.emit('push', headers, flags);
        } else if (!this.#server) {
          stream.sawHeaders = true;
          stream.emit('response', headers, flags);
        } else if (!stream.sawHeaders) {
          stream.sawHeaders = true;
          const authority = headers[':authority'] ?? headers['host'];
          if (typeof authority === 'string') stream.authority = authority;
          if (headers[':method'] === 'HEAD') {
            stream.headRequest = true;
            stream.end();
          }
          if (onServerStreamCreatedChannel.hasSubscribers) {
            onServerStreamCreatedChannel.publish({ stream, headers: channelHeaders(ev.h) });
          }
          if (onServerStreamStartChannel.hasSubscribers) {
            onServerStreamStartChannel.publish({ stream, headers: channelHeaders(ev.h) });
          }
          this.emit('stream', stream, headers, flags);
        }
      }
      if (ev.t === 'data' && ev.d !== undefined && ev.d.length > 0 && !stream.readableClosed) {
        stream.push(Buffer.from(ev.d, 'base64'));
      }
      if (ev.end === true) {
        stream.endStreamReceived = true;
        stream.endReadable();
      }
    }
  }

  get remoteSettings(): Settings {
    return this.#remoteSettings;
  }

  get localSettings(): Settings {
    return this.#localSettings;
  }

  #takeStream(id: number): Http2Stream {
    let stream = this.#streams.get(id);
    if (stream === undefined) {
      stream = this.#server ? new ServerHttp2Stream(this, id) : new ClientHttp2Stream(this, id);
      this.#streams.set(id, stream);
    }
    return stream;
  }

  request(headers?: HeaderObject | readonly string[], options?: { endStream?: boolean }): Http2Stream {
    const defaults: Array<[string, string]> = [
      [':method', 'GET'],
      [':path', '/'],
      [':scheme', this.#scheme],
    ];
    const headerObjectSource = headers !== undefined && !ArrayIsArray(headers) ? headers as HeaderObject : undefined;
    const hasHost = headerObjectSource !== undefined
      && (headerObjectSource['host'] !== undefined || headerObjectSource['Host'] !== undefined);
    if (!hasHost && this.#authority.length > 0) ArrayPrototypePush(defaults, [':authority', this.#authority]);
    const filled = fillHeaders(headers, defaults, true);
    const method = String(filled.object[':method'] ?? 'GET').toUpperCase();
    let end = options?.endStream;
    if (end === undefined) end = method === 'GET' || method === 'HEAD' || method === 'DELETE';
    const id = this.#apply(http2Request(this.#id, filled.names, filled.values, end));
    const stream = new ClientHttp2Stream(this, id ?? 0);
    stream.headersSent = true;
    if (end) {
      stream.writableEndedLocal = true;
      stream.markEndStream();
    }
    this.#streams.set(stream.id, stream);
    if (onClientStreamCreatedChannel.hasSubscribers) {
      onClientStreamCreatedChannel.publish({ stream, headers: filled.object });
    }
    // GET, HEAD, and DELETE send END_STREAM with the headers. Finish the writable
    // side so the stream can close once the response ends.
    if (end) stream.end();
    return stream;
  }

  sendHeaders(stream: number, names: string[], values: string[], end: boolean): void {
    if (this.#closed) return;
    this.#apply(http2Respond(this.#id, stream, names, values, end));
    if (end) this.#streams.get(stream)?.markEndStream();
  }

  get scheme(): string {
    return this.#scheme;
  }

  get authority(): string {
    return this.#authority;
  }

  startPush(parent: number, names: string[], values: string[]): ServerHttp2Stream {
    const id = this.#apply(http2Push(this.#id, parent, names, values));
    if (id === undefined) {
      throw coded(Error, 'ERR_HTTP2_ERROR', 'HTTP/2 push failed');
    }
    const stream = new ServerHttp2Stream(this, id);
    this.#streams.set(id, stream);
    return stream;
  }

  sendData(stream: number, data: Buffer, end: boolean): void {
    if (this.#closed) return;
    this.#apply(http2Data(this.#id, stream, data, end));
    if (end) this.#streams.get(stream)?.markEndStream();
  }

  ping(
    payload?: ArrayBufferView | ((err: Error | null, duration?: number, payload?: Buffer) => void),
    callback?: (err: Error | null, duration?: number, payload?: Buffer) => void,
  ): boolean {
    let cb = callback;
    let view: ArrayBufferView | undefined;
    if (typeof payload === 'function') cb = payload;
    else view = payload;
    if (view !== undefined) {
      if (!ArrayBuffer.isView(view)) {
        throw new ERR_INVALID_ARG_TYPE('payload', ['Buffer', 'TypedArray', 'DataView'], view);
      }
      if (view.byteLength !== 8) {
        throw coded(RangeError, 'ERR_HTTP2_PING_LENGTH', 'HTTP2 ping payload must be 8 bytes');
      }
    }
    if (cb !== undefined && typeof cb !== 'function') {
      throw new ERR_INVALID_ARG_TYPE('callback', 'function', cb);
    }
    const resource = new AsyncResource('HTTP2PING');
    const body = view === undefined ? Buffer.alloc(8) : Buffer.from(view.buffer, view.byteOffset, view.byteLength);
    if (this.#pingCount >= this.#maxPings) {
      const err = coded(Error, 'ERR_HTTP2_PING_CANCEL', 'HTTP2 ping cancelled');
      resource.runInAsyncScope(() => {
        cb?.(err);
      });
      resource.emitDestroy();
      return false;
    }
    const key = body.toString('base64');
    const queue = this.#pingWait.get(key) ?? [];
    ArrayPrototypePush(queue, { cb, at: Date.now(), resource, payload: body });
    this.#pingWait.set(key, queue);
    this.#pingCount++;
    this.#apply(http2Ping(this.#id, body));
    return true;
  }

  #ackPing(key: string): void {
    const queue = this.#pingWait.get(key);
    const pending = queue?.shift();
    if (pending === undefined) return;
    this.#pingCount--;
    const duration = Date.now() - pending.at;
    pending.resource.runInAsyncScope(() => {
      pending.cb?.(null, duration, pending.payload);
    });
    pending.resource.emitDestroy();
  }

  close(callback?: () => void): void {
    if (callback) this.once('close', callback);
    if (this.#closed) return;
    this.#leaving = true;
    const raw = http2Goaway(this.#id);
    const outcome = JSONParse(raw) as H2Outcome;
    if (outcome.w.length > 0 && this.#started) this.#write(Buffer.from(outcome.w, 'base64'));
    this.socket.end();
  }

  destroy(err?: Error): void {
    if (err !== undefined) this.emit('error', err);
    this.#finish();
  }

  ref(): this {
    this.socket.ref();
    return this;
  }

  unref(): this {
    this.socket.unref();
    return this;
  }

  #finish(): void {
    if (this.#closed) return;
    this.#closed = true;
    http2Close(this.#id);
    // The socket may still owe a read that already left the kernel. Destroy
    // streams only after that read is delivered, or the last response is lost.
    const streams = this.#streams;
    this.#streams = new SafeMap();
    const done = (): void => {
      for (const stream of streams.values()) stream.destroy();
      this.emit('close');
    };
    if (this.socket.closed) {
      done();
      return;
    }
    this.socket.once('close', done);
    this.socket.destroy();
  }
}

class ServerHttp2Session extends Http2Session {}

class ClientHttp2Session extends Http2Session {}

export class Http2Stream extends Duplex {
  id: number;
  session: Http2Session;
  headersSent = false;
  sawHeaders = false;
  pushed = false;
  writableEndedLocal = false;
  headRequest = false;
  endAfterHeaders = false;
  endStreamSent = false;
  endStreamReceived = false;
  readableClosed = false;
  authority = '';
  incoming: Array<[string, string]> = [];
  #readableEnded = false;
  #closeScheduled = false;

  constructor(session: Http2Session, id: number) {
    super({ allowHalfOpen: true });
    this.session = session;
    this.id = id;
  }

  _read(): void {}

  _destroy(err: Error | null, callback: (err?: Error | null) => void): void {
    // Node ends the readable side here, including after destroy() has marked
    // the stream destroyed. The client test waits for 'end' after destroy.
    this.push(null);
    callback(err);
  }

  _write(chunk: unknown, encoding: string, cb: (err?: Error | null) => void): void {
    try {
      const buf = chunkToBuffer(chunk, encoding);
      if (!this.headersSent) {
        this.session.sendHeaders(this.id, [':status'], ['200'], false);
        this.headersSent = true;
      }
      this.session.sendData(this.id, buf, false);
      cb();
    } catch (err) {
      cb(err instanceof Error ? err : new Error(String(err)));
    }
  }

  _final(cb: (err?: Error | null) => void): void {
    try {
      if (!this.headersSent) {
        // A HEAD push ends the writable side before respond(). Hold END_STREAM
        // until those headers go out.
        this.writableEndedLocal = true;
        this.endAfterHeaders = true;
        cb();
        return;
      }
      if (!this.writableEndedLocal) {
        this.session.sendData(this.id, Buffer.alloc(0), true);
      }
      this.writableEndedLocal = true;
      cb();
    } catch (err) {
      cb(err instanceof Error ? err : new Error(String(err)));
    }
  }

  respond(headers?: HeaderObject, options?: { endStream?: boolean }): void {
    const names: string[] = [];
    const values: string[] = [];
    const source: HeaderObject = headers ?? ObjectCreate(null);
    if (source[':status'] === undefined) {
      ArrayPrototypePush(names, ':status');
      ArrayPrototypePush(values, '200');
    }
    const keys = ObjectKeys(source);
    for (let i = 0; i < keys.length; i++) {
      const key = keys[i];
      if (!key.startsWith(':')) continue;
      ArrayPrototypePush(names, key.toLowerCase());
      ArrayPrototypePush(values, String(source[key]));
    }
    for (let i = 0; i < keys.length; i++) {
      const key = keys[i];
      if (key.startsWith(':')) continue;
      const value = source[key];
      const name = key.toLowerCase();
      if (ArrayIsArray(value)) {
        for (let j = 0; j < value.length; j++) {
          ArrayPrototypePush(names, name);
          ArrayPrototypePush(values, String(value[j]));
        }
      } else if (value !== undefined) {
        ArrayPrototypePush(names, name);
        ArrayPrototypePush(values, String(value));
      }
    }
    const status = Number(source[':status'] ?? 200);
    const end = options?.endStream === true
      || status === 204 || status === 205 || status === 304
      || this.headRequest
      || this.endAfterHeaders
      || this.writableEndedLocal;
    this.session.sendHeaders(this.id, names, values, end);
    this.headersSent = true;
    if (end) this.writableEndedLocal = true;
  }

  endReadable(): void {
    if (this.#readableEnded) return;
    this.#readableEnded = true;
    this.readableClosed = true;
    this.push(null);
    this.#maybeClose();
  }

  markEndStream(): void {
    this.endStreamSent = true;
    this.#maybeClose();
  }

  #maybeClose(): void {
    if (this.#closeScheduled || !this.#readableEnded || !this.endStreamSent || this.destroyed) return;
    this.#closeScheduled = true;
    // Let the current handler finish. A HEAD response can end the stream in
    // writeHead, and the caller still runs end() before close is observed.
    process.nextTick(() => {
      if (this.destroyed) return;
      // Close only after the reader has consumed the response. Resuming here
      // would emit 'close' before a paused client starts reading.
      if (this.readableEnded) this.destroy();
      else this.once('end', () => {
        if (!this.destroyed) this.destroy();
      });
    });
  }

  close(code = 0, callback?: () => void): void {
    if (this.destroyed) return;
    if (callback !== undefined) this.once('close', callback);
    const finishClose = (): void => {
      if (this.destroyed) return;
      if (code === 0 && this.session.pending(this.id)) {
        setTimeout(finishClose, 0);
        return;
      }
      this.session.rst(this.id, code);
      this.endReadable();
      if (code !== 0) {
        this.destroy();
        return;
      }
      // Let the peer read frames already written before this side reports close.
      // This runtime runs setImmediate and nextTick before socket reads.
      setTimeout(() => {
        if (this.destroyed) return;
        if (this.readableEnded) this.destroy();
        else this.once('end', () => {
          if (!this.destroyed) this.destroy();
        });
      }, 0);
    };
    // A clean close waits until queued writes have left, or the peer only
    // sees the first flow-control window.
    if (code === 0 && !this.writableFinished) {
      if (!this.writableEnded) this.end();
      this.once('finish', finishClose);
      return;
    }
    finishClose();
  }

  priority(_options?: Record<string, unknown>): void {
    process.emitWarning(
      'http2Stream.priority is longer supported after priority signalling was deprecated in RFC 9113',
      'DeprecationWarning',
      'DEP0194',
    );
  }

  respondWithFile(path: string, headers?: HeaderObject, options?: FileRespondOptions): void {
    let stat: { size: number; mtime: Date };
    try {
      stat = fs.statSync(path);
    } catch (err) {
      if (options?.onError !== undefined) {
        const error = err instanceof Error ? err : new Error(String(err));
        if (error.message.includes(', stat ')) error.message = error.message.replace(', stat ', ', open ');
        options.onError(error);
        return;
      }
      throw err;
    }
    this.#sendFile(stat, headers, options, (offset, length) => {
      const raw = fs.readFileSync(path);
      const file = Buffer.isBuffer(raw) ? raw : Buffer.from(raw);
      return file.subarray(offset, offset + length);
    });
  }

  respondWithFD(fd: number, headers?: HeaderObject, options?: FileRespondOptions): void {
    const stat = fs.fstatSync(fd);
    if (stat === undefined) {
      throw coded(Error, 'ERR_INVALID_ARG_VALUE', 'Invalid file descriptor');
    }
    this.#sendFile({ size: Number(stat.size), mtime: stat.mtime }, headers, options, (offset, length) => {
      const buf = Buffer.alloc(length);
      fs.readSync(fd, buf, 0, length, offset);
      return buf;
    });
  }

  #sendFile(
    stat: { size: number; mtime: Date },
    headers: HeaderObject | undefined,
    options: FileRespondOptions | undefined,
    read: (offset: number, length: number) => Buffer,
  ): void {
    const fields: HeaderObject = ObjectCreate(null);
    if (headers !== undefined) ObjectAssign(fields, headers);
    if (options?.statCheck !== undefined && options.statCheck(stat, fields) === false) return;
    const status = Number(fields[':status'] ?? 200);
    if (status === 204 || status === 205 || status === 304) {
      throw coded(Error, 'ERR_HTTP2_PAYLOAD_FORBIDDEN', `Responses with ${status} status must not have a payload`);
    }
    const offset = options?.offset ?? 0;
    const length = options?.length ?? stat.size - offset;
    if (fields['content-length'] === undefined) fields['content-length'] = length;
    const body = read(offset, length);
    this.respond(fields);
    if (body.length > 0) this.write(body);
    this.end();
  }
}

class ClientHttp2Stream extends Http2Stream {}

class ServerHttp2Stream extends Http2Stream {
  get pushAllowed(): boolean {
    return !this.destroyed
      && !this.session.closed
      && !this.session.destroyed
      && this.session.remoteSettings.enablePush !== false;
  }

  pushStream(
    headers?: HeaderObject,
    options?: { endStream?: boolean } | ((err: Error | null, stream?: Http2Stream, headers?: HeaderObject) => void),
    callback?: (err: Error | null, stream?: Http2Stream, headers?: HeaderObject) => void,
  ): void {
    if (!this.pushAllowed) throw new ERR_HTTP2_PUSH_DISABLED();
    if (this.id % 2 === 0) throw new ERR_HTTP2_NESTED_PUSH();
    let cb = callback;
    let opts = typeof options === 'function' ? undefined : options;
    if (typeof options === 'function') cb = options;
    if (typeof cb !== 'function') {
      throw new ERR_INVALID_ARG_TYPE('callback', 'function', cb);
    }
    const defaults: Array<[string, string]> = [
      [':method', 'GET'],
      [':path', '/'],
      [':scheme', this.session.scheme],
    ];
    const authority = this.authority.length > 0 ? this.authority : this.session.authority;
    if (authority.length > 0) ArrayPrototypePush(defaults, [':authority', authority]);
    const filled = fillHeaders(headers, defaults, true);
    let end = opts?.endStream === true;
    const head = filled.object[':method'] === 'HEAD';
    if (head) end = true;
    const stream = this.session.startPush(this.id, filled.names, filled.values);
    stream.authority = authority;
    stream.endReadable();
    if (head) stream.headRequest = true;
    if (end) stream.end();
    if (onServerStreamCreatedChannel.hasSubscribers) {
      onServerStreamCreatedChannel.publish({ stream, headers: filled.object });
    }
    const done = cb;
    process.nextTick(() => {
      if (onServerStreamStartChannel.hasSubscribers) {
        onServerStreamStartChannel.publish({ stream, headers: filled.object });
      }
      done(null, stream, filled.object);
    });
  }
}

interface FileRespondOptions {
  statCheck?: (stat: { size: number; mtime: Date }, headers: HeaderObject) => boolean | void;
  onError?: (err: Error) => void;
  offset?: number;
  length?: number;
}

type RequestListener = (req: Http2ServerRequest, res: Http2ServerResponse) => void;

function wireSession(server: Emitter, session: Http2Session): void {
  session.on('stream', (stream: Http2Stream, headers: HeaderObject) => {
    server.emit('stream', stream, headers, 0);
    if (server.listenerCount('request') > 0) {
      const request = new Http2ServerRequest(stream, headers);
      const response = new Http2ServerResponse(stream);
      response.req = request;
      server.emit('request', request, response);
    }
  });
  session.on('error', (err: Error) => {
    server.emit('sessionError', err);
  });
}

function armTimeout(server: Emitter, socket: NetSocket, msecs: () => number): void {
  const ms = msecs();
  if (ms > 0) socket.setTimeout(ms);
  socket.on('timeout', () => {
    server.emit('timeout', socket);
  });
}

interface Http2ServerOptions extends ServerOptions {
  maxOutstandingPings?: number;
  settings?: Settings;
}

export class Http2Server extends NetServer {
  #timeoutMs = 0;
  #maxPings: number;
  #settings: Settings | undefined;

  constructor(options?: Http2ServerOptions, requestListener?: RequestListener) {
    super({
      allowHalfOpen: options?.allowHalfOpen,
      pauseOnConnect: options?.pauseOnConnect,
      highWaterMark: options?.highWaterMark,
      noDelay: options?.noDelay,
    });
    this.#maxPings = options?.maxOutstandingPings ?? 10;
    this.#settings = options?.settings;
    this.on('connection', (socket: NetSocket) => {
      armTimeout(this, socket, () => this.#timeoutMs);
      const session = new ServerHttp2Session(socket, true, 'http', '', this.#maxPings, this.#settings);
      session.start();
      this.emit('session', session);
      wireSession(this, session);
    });
    if (requestListener) this.on('request', requestListener);
  }

  get timeout(): number {
    return this.#timeoutMs;
  }

  setTimeout(msecs: number, callback?: () => void): this {
    if (callback !== undefined && typeof callback !== 'function') {
      throw new ERR_INVALID_ARG_TYPE('callback', 'function', callback);
    }
    this.#timeoutMs = msecs;
    if (callback !== undefined) this.once('timeout', callback);
    return this;
  }
}

interface SecureServerOptions extends TLSSocketOptions {
  maxOutstandingPings?: number;
  settings?: Settings;
}

export class Http2SecureServer extends TlsServerClass {
  #timeoutMs = 0;
  #maxPings: number;
  #settings: Settings | undefined;

  constructor(options?: SecureServerOptions, requestListener?: RequestListener) {
    const opts: TLSSocketOptions = ObjectAssign({}, options ?? {});
    if (opts.ALPNProtocols === undefined) opts.ALPNProtocols = ['h2'];
    super(opts);
    this.#maxPings = options?.maxOutstandingPings ?? 10;
    this.#settings = options?.settings;
    this.on('secureConnection', (socket: TLSSocketClass) => {
      armTimeout(this, socket, () => this.#timeoutMs);
      const session = new ServerHttp2Session(socket, true, 'https', '', this.#maxPings, this.#settings);
      session.start();
      this.emit('session', session);
      wireSession(this, session);
    });
    if (requestListener) this.on('request', requestListener);
  }

  get timeout(): number {
    return this.#timeoutMs;
  }

  setTimeout(msecs: number, callback?: () => void): this {
    if (callback !== undefined && typeof callback !== 'function') {
      throw new ERR_INVALID_ARG_TYPE('callback', 'function', callback);
    }
    this.#timeoutMs = msecs;
    if (callback !== undefined) this.once('timeout', callback);
    return this;
  }
}

export interface ClientSessionOptions {
  maxOutstandingPings?: number;
  rejectUnauthorized?: boolean;
  ca?: string | Buffer | Array<string | Buffer>;
  servername?: string;
  ALPNProtocols?: string[];
  settings?: Settings;
}

interface ParsedAuthority {
  scheme: string;
  host: string;
  port: number;
  authority: string;
}

function parseAuthority(input: string): ParsedAuthority {
  let rest = input;
  let scheme = 'https';
  if (rest.startsWith('http://')) {
    scheme = 'http';
    rest = rest.slice(7);
  } else if (rest.startsWith('https://')) {
    rest = rest.slice(8);
  }
  const slash = rest.indexOf('/');
  if (slash >= 0) rest = rest.slice(0, slash);
  let host = rest;
  let port = scheme === 'https' ? 443 : 80;
  if (!rest.startsWith('[')) {
    const colon = rest.lastIndexOf(':');
    if (colon > 0) {
      host = rest.slice(0, colon);
      port = Number(rest.slice(colon + 1));
    }
  }
  return { scheme, host, port, authority: rest };
}

export function connect(
  authority: string,
  options?: ClientSessionOptions | (() => void),
  listener?: () => void,
): Http2Session {
  let opts: ClientSessionOptions = {};
  let onConnect = listener;
  if (typeof options === 'function') onConnect = options;
  else if (options !== undefined) opts = options;
  const target = parseAuthority(authority);
  const maxPings = opts.maxOutstandingPings ?? 10;
  let socket: NetSocket;
  if (target.scheme === 'http') {
    socket = net.connect({ host: target.host, port: target.port });
  } else {
    socket = tls.connect({
      host: target.host,
      port: target.port,
      servername: opts.servername ?? target.host,
      rejectUnauthorized: opts.rejectUnauthorized,
      ca: opts.ca,
      ALPNProtocols: opts.ALPNProtocols ?? ['h2'],
    });
  }
  const session = new ClientHttp2Session(socket, false, target.scheme, target.authority, maxPings, opts.settings);
  if (onConnect) session.on('connect', onConnect);
  socket.on('connect', () => {
    session.start();
  });
  return session;
}

export function createServer(
  options?: Http2ServerOptions | RequestListener,
  onRequest?: RequestListener,
): Http2Server {
  let opts: Http2ServerOptions | undefined;
  let listener = onRequest;
  if (typeof options === 'function') listener = options;
  else opts = options;
  return new Http2Server(opts, listener);
}

export function createSecureServer(
  options?: SecureServerOptions | RequestListener,
  onRequest?: RequestListener,
): Http2SecureServer {
  let opts: SecureServerOptions | undefined;
  let listener = onRequest;
  if (typeof options === 'function') listener = options;
  else opts = options;
  return new Http2SecureServer(opts, listener);
}

export const sensitiveHeaders: symbol = kSensitiveHeaders;

const core = {
  connect,
  constants,
  createServer,
  createSecureServer,
  getDefaultSettings,
  getPackedSettings,
  getUnpackedSettings,
  sensitiveHeaders,
  Http2Session,
  Http2Stream,
  ServerHttp2Session,
  ClientHttp2Session,
  Http2Server,
  Http2SecureServer,
  Http2ServerRequest,
  Http2ServerResponse,
};
export {
  constants,
  getDefaultSettings,
  Http2Session,
  ServerHttp2Session,
  ClientHttp2Session,
  Http2ServerRequest,
  Http2ServerResponse,
};
export default core;
export { core as 'module.exports' };
