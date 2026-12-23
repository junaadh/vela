// Copyright Joyent, Inc. and other Node contributors.
//
// Permission is hereby granted, free of charge, to any person obtaining a
// copy of this software and associated documentation files (the
// "Software"), to deal in the Software without restriction, including
// without limitation the rights to use, copy, modify, merge, publish,
// distribute, sublicense, and/or sell copies of the Software, and to permit
// persons to whom the Software is furnished to do so, subject to the
// following conditions:
//
// The above copyright notice and this permission notice shall be included
// in all copies or substantial portions of the Software.
//
// THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS
// OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF
// MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN
// NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM,
// DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR
// OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE
// USE OR OTHER DEALINGS IN THE SOFTWARE.

// Ported from Node.js v26.12.1, lib/http.js (MIT: see crates/vela-node/LICENSE).
// The code is Node's; Vela's changes are types, ES module imports and exports in place of
// `require` and `module.exports`, and what a `Vela:` comment says.

import { validateInteger, validateObject } from 'node:internal/validators';
import httpAgent, { Agent, type AgentOptions } from 'node:_http_agent';
import { ClientRequest, type RequestOptions, type ResponseListener } from 'node:_http_client';
import { methods, parsers } from 'node:_http_common';
import { IncomingMessage } from 'node:_http_incoming';
import { codes } from 'node:internal/errors';
import { isArrayBufferView, isUint8Array } from 'node:internal/util/types';
import {
  isValidHeaderName,
  isValidHeaderValue,
  validateHeaderName,
  validateHeaderValue,
  OutgoingMessage,
} from 'node:_http_outgoing';
import {
  _connectionListener,
  STATUS_CODES,
  Server,
  ServerResponse,
  type RequestListener,
  type ServerOptions,
} from 'node:_http_server';
import { parseProxyUrl, getGlobalAgent, type ProxyEnv } from 'node:internal/http';
import { getOptionValue } from 'node:internal/options';
import { URL } from 'node:internal/url';
import { mask } from 'vela:node/buffer';

const {
  TypedArrayPrototypeSet,
  Uint8Array,
} = primordials;

const {
  ERR_INVALID_ARG_TYPE,
  ERR_INVALID_ARG_VALUE,
  ERR_OUT_OF_RANGE,
  ERR_PROXY_INVALID_CONFIG,
} = codes;

/** Vela: undici's classes, which are the globals here too. */
const webGlobals: { WebSocket?: unknown; CloseEvent?: unknown; MessageEvent?: unknown } = globalThis as object;

let maxHeaderSize: number | undefined;

/** Returns a new instance of `http.Server`. */
function createServer(opts?: ServerOptions | RequestListener | null, requestListener?: RequestListener): Server {
  return new Server(opts, requestListener);
}

/** Makes an HTTP request. */
function request(
  url: string | URL | RequestOptions,
  options?: RequestOptions | ResponseListener | null,
  cb?: ResponseListener,
): ClientRequest {
  return new ClientRequest(url, options, cb);
}

/** Makes a `GET` HTTP request. */
function get(
  url: string | URL | RequestOptions,
  options?: RequestOptions | ResponseListener | null,
  cb?: ResponseListener,
): ClientRequest {
  const req = request(url, options, cb);
  req.end();
  return req;
}

// Vela: undici's dispatcher, which this also changes for `fetch`, does not exist here.
function setGlobalProxyFromEnv(env: ProxyEnv = process.env): () => void {
  validateObject(env, 'proxyEnv');
  const httpProxy = parseProxyUrl(env, 'http:');
  const httpsProxy = parseProxyUrl(env, 'https:');
  const noProxy = env.no_proxy || env.NO_PROXY;

  if (!httpProxy && !httpsProxy) {
    return () => {};
  }

  if (httpProxy && !URL.canParse(httpProxy)) {
    throw new ERR_PROXY_INVALID_CONFIG(httpProxy);
  }
  if (httpsProxy && !URL.canParse(httpsProxy)) {
    throw new ERR_PROXY_INVALID_CONFIG(httpsProxy);
  }

  let originalHttpsAgent: typeof http.globalAgent | undefined;
  let originalHttpAgent: typeof http.globalAgent | undefined;

  if (httpProxy) {
    originalHttpAgent = http.globalAgent;
    http.globalAgent = getGlobalAgent(env, httpAgent.Agent);
  }
  if (httpsProxy && !!process.versions.openssl) {
    const { default: https } = require('node:https') as typeof import('node:https');
    originalHttpsAgent = https.globalAgent;
    https.globalAgent = getGlobalAgent(env, https.Agent);
  }

  return function restore() {
    if (originalHttpAgent) {
      http.globalAgent = originalHttpAgent;
    }
    if (originalHttpsAgent) {
      const { default: https } = require('node:https') as typeof import('node:https');
      https.globalAgent = originalHttpsAgent as typeof https.globalAgent;
    }
  };
}

/** Packs a 4-byte mask into a uint32, with byte k in bits 8k..8k+7. */
function maskKeyToUint32(key: unknown): number {
  if (!isArrayBufferView(key)) {
    throw new ERR_INVALID_ARG_TYPE('mask', ['Buffer', 'TypedArray', 'DataView'], key);
  }
  if (key.byteLength !== 4) {
    throw new ERR_INVALID_ARG_VALUE('mask', key, 'must be 4 bytes long');
  }
  const bytes = isUint8Array(key) ?
    key :
    new Uint8Array(key.buffer, key.byteOffset, 4);
  return (bytes[0] | (bytes[1] << 8) | (bytes[2] << 16) | (bytes[3] << 24)) >>> 0;
}

/**
 * XORs `length` bytes of `source` with the repeating 4-byte `key` and writes
 * the result to `output` at `offset` (RFC 6455, Section 5.3).
 */
function websocketMask(source: unknown, key: unknown, output: unknown, offset: number, length: number): void {
  if (!isArrayBufferView(source)) {
    throw new ERR_INVALID_ARG_TYPE('source', ['Buffer', 'TypedArray', 'DataView'], source);
  }
  const maskValue = maskKeyToUint32(key);
  if (!isArrayBufferView(output)) {
    throw new ERR_INVALID_ARG_TYPE('output', ['Buffer', 'TypedArray', 'DataView'], output);
  }
  const outputLength = output.byteLength;
  validateInteger(offset, 'offset', 0, outputLength);
  validateInteger(length, 'length', 0, source.byteLength);
  if (length > outputLength - offset) {
    throw new ERR_OUT_OF_RANGE('length', `<= ${outputLength - offset}`, length);
  }
  // Vela: the binding masks in place, so the bytes are copied first.
  if (length === 0) return;
  const to = new Uint8Array(output.buffer, output.byteOffset + offset, length);
  if (output.buffer !== source.buffer || to.byteOffset !== source.byteOffset) {
    TypedArrayPrototypeSet(to, new Uint8Array(source.buffer, source.byteOffset, length));
  }
  mask(to, maskValue);
}

/** XORs every byte of `buffer` with the repeating 4-byte `key`, in place. */
function websocketUnmask(buffer: unknown, key: unknown): void {
  if (!isArrayBufferView(buffer)) {
    throw new ERR_INVALID_ARG_TYPE('buffer', ['Buffer', 'TypedArray', 'DataView'], buffer);
  }
  const maskValue = maskKeyToUint32(key);
  // Not even a view of nothing can be made of a buffer that was moved.
  if (buffer.byteLength > 0) mask(new Uint8Array(buffer.buffer, buffer.byteOffset, buffer.byteLength), maskValue);
}

// Vela: the accessors are of the object itself; Node adds them to its `module.exports`.
const http = {
  _connectionListener,
  METHODS: methods.toSorted(),
  STATUS_CODES,
  Agent: httpAgent.Agent,
  ClientRequest,
  IncomingMessage,
  OutgoingMessage,
  Server,
  ServerResponse,
  createServer,
  isValidHeaderName,
  isValidHeaderValue,
  validateHeaderName,
  validateHeaderValue,
  get,
  request,
  setMaxIdleHTTPParsers(max: number): void {
    validateInteger(max, 'max', 1);
    parsers.max = max;
  },
  setGlobalProxyFromEnv,
  websocketMask,
  websocketUnmask,
  get maxHeaderSize(): number {
    maxHeaderSize ??= getOptionValue('--max-http-header-size') as number;
    return maxHeaderSize;
  },
  get globalAgent() {
    return httpAgent.globalAgent;
  },
  set globalAgent(value) {
    httpAgent.globalAgent = value;
  },
  get WebSocket() {
    return webGlobals.WebSocket;
  },
  get CloseEvent() {
    return webGlobals.CloseEvent;
  },
  get MessageEvent() {
    return webGlobals.MessageEvent;
  },
};
const { METHODS, setMaxIdleHTTPParsers, globalAgent } = http;
const headerSize = http.maxHeaderSize;

export default http;
export { http as 'module.exports' };
export {
  _connectionListener,
  METHODS,
  STATUS_CODES,
  Agent,
  ClientRequest,
  IncomingMessage,
  OutgoingMessage,
  Server,
  ServerResponse,
  createServer,
  isValidHeaderName,
  isValidHeaderValue,
  validateHeaderName,
  validateHeaderValue,
  get,
  globalAgent,
  headerSize as maxHeaderSize,
  request,
  setMaxIdleHTTPParsers,
  setGlobalProxyFromEnv,
  websocketMask,
  websocketUnmask,
};
export type { AgentOptions, RequestListener, RequestOptions, ResponseListener, ServerOptions };
