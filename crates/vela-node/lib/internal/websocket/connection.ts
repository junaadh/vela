// Ported from Node.js v26.12.1's undici, lib/web/websocket/connection.js (MIT: see crates/vela-node/LICENSE).
// Vela: the handshake is a request of node:http, with the headers undici's fetch sends.

import { Buffer } from 'node:buffer';
import { hash, randomBytes } from 'node:crypto';
import http, { type ClientRequest, type IncomingMessage } from 'node:http';
import https from 'node:https';
import type { NetSocketClass as Socket } from 'node:net';
import { DOMException } from 'node:internal/per_context/domexception';
import type { URL } from 'node:internal/url';
import { CLOSED, CLOSING, CONNECTING, OPEN, Opcode, createFrame } from 'node:internal/websocket/frame';

const {
  ArrayIsArray,
  ArrayPrototypeIncludes,
  ArrayPrototypeJoin,
  ArrayPrototypePush,
  Number,
  SafeMap,
  StringPrototypeIndexOf,
  StringPrototypeSlice,
  StringPrototypeSplit,
  StringPrototypeToLowerCase,
  StringPrototypeTrim,
} = primordials;

const UID = '258EAFA5-E914-47DA-95CA-C5AB0DC85B11';

/** What a WebSocket and the parser of its frames share. */
export interface Handler {
  onConnectionEstablished(response: IncomingMessage, extensions: Map<string, string>): void;
  onMessage(opcode: Opcode, data: Buffer): void;
  onSocketData(chunk: Buffer): void;
  onSocketError(error: Error): void;
  onSocketClose(): void;
  onPing(body: Buffer): void;
  onPong(body: Buffer): void;
  readyState: number;
  socket: Socket | null;
  sentClose: boolean;
  receivedClose: boolean;
  request: ClientRequest | null;
}

/** `name=value` pairs of a Sec-WebSocket-Extensions header. */
function parseExtensions(header: string): Map<string, string> {
  const extensions = new SafeMap<string, string>();
  const parts = StringPrototypeSplit(header, ';');
  for (let i = 0; i < parts.length; i++) {
    const at = StringPrototypeIndexOf(parts[i], '=');
    const name = at < 0 ? parts[i] : StringPrototypeSlice(parts[i], 0, at);
    const value = at < 0 ? '' : StringPrototypeSlice(parts[i], at + 1);
    extensions.set(StringPrototypeTrim(name), StringPrototypeTrim(value));
  }
  return extensions;
}

/** Whether `given`, pairs of names and values, has header `name`. */
function has(given: string[], name: string): boolean {
  for (let i = 0; i < given.length; i += 2) {
    if (StringPrototypeToLowerCase(given[i]) === name) return true;
  }
  return false;
}

/** Opens a connection to `url`, with `given` headers (pairs of names and values) as well. */
export function establishWebSocketConnection(url: URL, protocols: string[], handler: Handler, given: string[]): ClientRequest {
  const key = randomBytes(16).toString('base64');
  const headers = ['host', url.host, 'connection', 'upgrade', 'upgrade', 'websocket'];
  for (let i = 0; i < given.length; i++) ArrayPrototypePush(headers, given[i]);
  ArrayPrototypePush(headers, 'sec-websocket-key', key, 'sec-websocket-version', '13');
  if (protocols.length > 0) ArrayPrototypePush(headers, 'sec-websocket-protocol', ArrayPrototypeJoin(protocols, ', '));
  ArrayPrototypePush(headers, 'sec-websocket-extensions', 'permessage-deflate; client_max_window_bits');
  const defaults = [
    'accept', '*/*', 'accept-language', '*', 'sec-fetch-mode', 'websocket', 'user-agent', 'node',
    'pragma', 'no-cache', 'cache-control', 'no-cache', 'accept-encoding', 'gzip, deflate',
  ];
  for (let i = 0; i < defaults.length; i += 2) {
    if (!has(given, defaults[i])) ArrayPrototypePush(headers, defaults[i], defaults[i + 1]);
  }
  const secure = url.protocol === 'wss:';
  const { hostname } = url;
  const request = (secure ? https : http).request({
    // Not the brackets of an IPv6 address.
    hostname: hostname[0] === '[' ? StringPrototypeSlice(hostname, 1, -1) : hostname,
    port: url.port === '' ? (secure ? 443 : 80) : Number(url.port),
    path: url.pathname + url.search,
    headers,
    agent: false,
  });
  request.on('upgrade', (response: IncomingMessage, socket: Socket, head: Buffer) => {
    const extensions = accepted(response, key, protocols);
    if (extensions === undefined) {
      socket.destroy();
      failWebsocketConnection(handler);
      return;
    }
    handler.socket = socket;
    socket.on('data', handler.onSocketData);
    socket.on('close', handler.onSocketClose);
    socket.on('error', handler.onSocketError);
    handler.onConnectionEstablished(response, extensions);
    if (head.length > 0) handler.onSocketData(head);
  });
  request.on('response', () => failWebsocketConnection(handler));
  request.on('error', () => failWebsocketConnection(handler));
  request.end();
  return request;
}

export function headerOf(response: IncomingMessage, name: string): string | undefined {
  const value = response.headers[name];
  return ArrayIsArray(value) ? ArrayPrototypeJoin(value, ', ') : value;
}

/** The extensions a handshake agreed on; undefined when it is not a good one. */
function accepted(response: IncomingMessage, key: string, protocols: string[]): Map<string, string> | undefined {
  const lower = (name: string): string => StringPrototypeToLowerCase(headerOf(response, name) ?? '');
  if (response.statusCode !== 101 || lower('upgrade') !== 'websocket' || lower('connection') !== 'upgrade') {
    return undefined;
  }
  if (headerOf(response, 'sec-websocket-accept') !== hash('sha1', key + UID, 'base64')) return undefined;
  const protocol = headerOf(response, 'sec-websocket-protocol');
  if (protocol === undefined ? protocols.length > 0 : !ArrayPrototypeIncludes(protocols, protocol)) return undefined;
  const header = headerOf(response, 'sec-websocket-extensions');
  if (header === undefined) return new SafeMap();
  const extensions = parseExtensions(header);
  return extensions.has('permessage-deflate') ? extensions : undefined;
}

/** Begins the closing handshake. */
export function closeWebSocketConnection(handler: Handler, code: number | null, reason: string): void {
  if (handler.readyState === CLOSED || handler.readyState === CLOSING) return;
  if (handler.readyState !== OPEN) {
    failWebsocketConnection(handler);
    handler.readyState = CLOSING;
    return;
  }
  if (!handler.sentClose && !handler.receivedClose) {
    if (reason.length !== 0 && code === null) code = 1000;
    let body: Buffer | undefined;
    if (code !== null) {
      body = Buffer.allocUnsafe(2 + Buffer.byteLength(reason));
      body.writeUInt16BE(code, 0);
      body.write(reason, 2, 'utf-8');
    }
    handler.socket?.write(createFrame(Opcode.Close, body));
    handler.sentClose = true;
  }
  handler.readyState = CLOSING;
}

export function validateCloseCodeAndReason(code: number | null, reason: string): void {
  if (code !== null && code !== 1000 && (code < 3000 || code > 4999)) {
    throw new DOMException('invalid code', 'InvalidAccessError');
  }
  const length = Buffer.byteLength(reason);
  if (length > 123) {
    throw new DOMException(`Reason must be less than 123 bytes; received ${length}`, 'SyntaxError');
  }
}

/** Ends the connection, telling the server why if there is one. */
export function failWebsocketConnection(handler: Handler, code: number | null = null, reason = ''): void {
  if (handler.readyState === OPEN) closeWebSocketConnection(handler, code, reason);
  if (handler.readyState === CONNECTING) {
    // Its own error is not news.
    handler.request?.removeAllListeners('response');
    handler.request?.destroy();
    handler.onSocketClose();
  } else if (handler.socket !== null && !handler.socket.destroyed) {
    handler.socket.destroy();
  }
}
