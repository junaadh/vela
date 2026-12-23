// Ported from Node.js v26.12.1's undici, lib/web/websocket/websocket.js (MIT: see crates/vela-node/LICENSE).

import { Blob, isBlob } from 'node:internal/blob';
import { Buffer } from 'node:buffer';
import { channel } from 'node:diagnostics_channel';
import type { IncomingMessage } from 'node:http';
import { Event, EventTarget } from 'node:internal/event_target';
import {
  CloseEvent,
  ErrorEvent,
  MessageEvent,
  argumentLengthCheck,
  illegalInvocation,
  toDOMString,
  toUSVString,
} from 'node:internal/events/websocket';
import { DOMException } from 'node:internal/per_context/domexception';
import { addUncloneable } from 'node:internal/structured_clone';
import { URL } from 'node:internal/url';
import { defineToStringTag, kEnumerableProperty } from 'node:internal/util';
import { isAnyArrayBuffer } from 'node:internal/util/types';
import {
  closeWebSocketConnection,
  establishWebSocketConnection,
  failWebsocketConnection,
  headerOf,
  validateCloseCodeAndReason,
  type Handler,
} from 'node:internal/websocket/connection';
import { CLOSED, CLOSING, CONNECTING, OPEN, Opcode, SendQueue } from 'node:internal/websocket/frame';
import { ByteParser, utf8Decode } from 'node:internal/websocket/receiver';

const {
  ArrayBufferIsView,
  ArrayPrototypePush,
  MathCeil,
  MathFloor,
  MathMax,
  MathMin,
  Number,
  NumberIsNaN,
  ObjectDefineProperties,
  ObjectKeys,
  RegExpPrototypeExec,
  SafeSet,
  String,
  StringPrototypeEndsWith,
  StringPrototypeToLowerCase,
  SymbolFor,
  SymbolIterator,
  TypeError,
  Uint8Array,
} = primordials;

const kRef: unique symbol = SymbolFor('nodejs.ref') as typeof kRef;
const kUnref: unique symbol = SymbolFor('nodejs.unref') as typeof kUnref;

const openChannel = channel('undici:websocket:open');
const closeChannel = channel('undici:websocket:close');
const errorChannel = channel('undici:websocket:socket_error');
const pingChannel = channel('undici:websocket:ping');
const pongChannel = channel('undici:websocket:pong');

type Listener = ((event: Event) => void) | null;
type Payload = string | ArrayBufferLike | ArrayBufferView | Blob;

const isObject = (value: unknown): value is object =>
  (typeof value === 'object' && value !== null) || typeof value === 'function';

function urlRecord(url: string): URL {
  let record: URL;
  try {
    record = new URL(url);
  } catch (error) {
    throw new DOMException(error, 'SyntaxError');
  }
  if (record.protocol === 'http:') record.protocol = 'ws:';
  else if (record.protocol === 'https:') record.protocol = 'wss:';
  if (record.protocol !== 'ws:' && record.protocol !== 'wss:') {
    throw new DOMException('expected a ws: or wss: url', 'SyntaxError');
  }
  if (record.hash.length !== 0 || StringPrototypeEndsWith(record.href, '#')) {
    throw new DOMException('hash', 'SyntaxError');
  }
  return record;
}

/** Web IDL's `(DOMString or sequence<DOMString>)`, as a list. */
function toProtocols(value: unknown, prefix?: string, context?: string): string[] {
  if (!isObject(value) || !(SymbolIterator in value)) return [toDOMString(value, prefix, context)];
  const out: string[] = [];
  for (const item of value as Iterable<unknown>) {
    ArrayPrototypePush(out, toDOMString(item, undefined, `undefined[${out.length}]`));
  }
  return out;
}

/** Names and values, in turn, of what `new Headers` takes. */
function toHeaders(init: unknown): string[] {
  const out: string[] = [];
  if (init === undefined || init === null) return out;
  if (isObject(init) && SymbolIterator in init) {
    for (const pair of init as Iterable<[unknown, unknown]>) ArrayPrototypePush(out, String(pair[0]), String(pair[1]));
    return out;
  }
  const keys = ObjectKeys(init);
  for (let i = 0; i < keys.length; i++) ArrayPrototypePush(out, keys[i], String((init as Record<string, unknown>)[keys[i]]));
  return out;
}

function validProtocols(protocols: string[]): boolean {
  const seen = new SafeSet<string>();
  for (let i = 0; i < protocols.length; i++) {
    // A token of HTTP.
    if (RegExpPrototypeExec(/^[!#$%&'*+\-.0-9A-Z^_`a-z|~]+$/, protocols[i]) === null) return false;
    seen.add(StringPrototypeToLowerCase(protocols[i]));
  }
  return seen.size === protocols.length;
}

let isWebSocket: (value: unknown) => boolean;

function brandCheck(value: unknown): void {
  if (!isWebSocket(value)) throw illegalInvocation();
}

export class WebSocket extends EventTarget {
  #events: { open: Listener; error: Listener; close: Listener; message: Listener } =
    { open: null, error: null, close: null, message: null };
  #bufferedAmount = 0;
  #protocol = '';
  #extensions = '';
  #refed = true;
  #sendQueue: SendQueue | null = null;
  #url: URL;
  #binaryType: 'blob' | 'arraybuffer' = 'blob';
  #parser: ByteParser | null = null;
  #handler: Handler = {
    onConnectionEstablished: (response, extensions) => this.#onConnectionEstablished(response, extensions),
    onMessage: (opcode, data) => this.#onMessage(opcode, data),
    onSocketData: (chunk) => {
      if (this.#parser !== null && !this.#parser.write(chunk)) this.#handler.socket?.pause();
    },
    onSocketError: (error) => {
      this.#handler.readyState = CLOSING;
      if (errorChannel.hasSubscribers) errorChannel.publish(error);
      this.#handler.socket?.destroy();
    },
    onSocketClose: () => this.#onSocketClose(),
    onPing: (payload) => {
      if (pingChannel.hasSubscribers) pingChannel.publish({ payload, websocket: this });
    },
    onPong: (payload) => {
      if (pongChannel.hasSubscribers) pongChannel.publish({ payload, websocket: this });
    },
    readyState: CONNECTING,
    socket: null,
    sentClose: false,
    receivedClose: false,
    request: null,
  };

  static {
    isWebSocket = (value) => isObject(value) && #handler in value;
  }

  constructor(url: unknown, protocols: unknown = []) {
    super();
    addUncloneable(this);
    argumentLengthCheck(arguments.length, 1, 'WebSocket constructor');
    let list: string[];
    let headers: string[] = [];
    if (isObject(protocols) && !(SymbolIterator in protocols)) {
      const init = protocols as { protocols?: unknown; headers?: unknown };
      const given = init.protocols;
      list = given === undefined ? [] : toProtocols(given);
      headers = toHeaders(init.headers);
    } else {
      list = toProtocols(protocols);
    }
    const record = urlRecord(toUSVString(url));
    if (!validProtocols(list)) throw new DOMException('Invalid Sec-WebSocket-Protocol value', 'SyntaxError');
    this.#url = record;
    this.#handler.request = establishWebSocketConnection(record, list, this.#handler, headers);
  }

  close(code: unknown = undefined, reason: unknown = undefined): void {
    brandCheck(this);
    let status: number | null = null;
    if (code !== undefined) {
      // Web IDL's [Clamp] unsigned short, as undici rounds it.
      const n = Number(code);
      const clamped = NumberIsNaN(n) ? 0 : MathMin(MathMax(n, 0), 65535);
      status = MathFloor(clamped) % 2 === 0 ? MathFloor(clamped) : MathCeil(clamped);
    }
    const text = reason === undefined ? '' : toUSVString(reason);
    validateCloseCodeAndReason(status, text);
    closeWebSocketConnection(this.#handler, status, text);
  }

  send(data: unknown): void {
    brandCheck(this);
    argumentLengthCheck(arguments.length, 1, 'WebSocket.send');
    const payload: Payload = isBlob(data) || isAnyArrayBuffer(data) || ArrayBufferIsView(data) ? data : toUSVString(data);
    const { readyState } = this.#handler;
    if (readyState === CONNECTING) throw new DOMException('Sent before connected.', 'InvalidStateError');
    if (readyState !== OPEN || this.#sendQueue === null) return;
    if (isBlob(payload)) {
      const { size } = payload;
      this.#bufferedAmount += size;
      this.#sendQueue.addBlob(payload, () => {
        this.#bufferedAmount -= size;
      });
      return;
    }
    const bytes = typeof payload === 'string' ? Buffer.from(payload)
      : ArrayBufferIsView(payload) ? new Uint8Array(payload.buffer, payload.byteOffset, payload.byteLength)
        : new Uint8Array(payload);
    this.#bufferedAmount += bytes.byteLength;
    this.#sendQueue.add(typeof payload === 'string' ? Opcode.Text : Opcode.Binary, bytes, () => {
      this.#bufferedAmount -= bytes.byteLength;
    });
  }

  get readyState(): number {
    brandCheck(this);
    return this.#handler.readyState;
  }

  get bufferedAmount(): number {
    brandCheck(this);
    return this.#bufferedAmount;
  }

  get url(): string {
    brandCheck(this);
    return this.#url.href;
  }

  get extensions(): string {
    brandCheck(this);
    return this.#extensions;
  }

  get protocol(): string {
    brandCheck(this);
    return this.#protocol;
  }

  #setListener(type: 'open' | 'error' | 'close' | 'message', value: unknown): void {
    const before = this.#events[type];
    if (before !== null) this.removeEventListener(type, before);
    if (!isObject(value)) {
      this.#events[type] = null;
      return;
    }
    const listener = value as Listener;
    this.#events[type] = listener;
    this.addEventListener(type, typeof value === 'function' ? listener : () => {});
  }

  get onopen(): Listener {
    brandCheck(this);
    return this.#events.open;
  }

  set onopen(fn: Listener) {
    brandCheck(this);
    this.#setListener('open', fn);
  }

  get onerror(): Listener {
    brandCheck(this);
    return this.#events.error;
  }

  set onerror(fn: Listener) {
    brandCheck(this);
    this.#setListener('error', fn);
  }

  get onclose(): Listener {
    brandCheck(this);
    return this.#events.close;
  }

  set onclose(fn: Listener) {
    brandCheck(this);
    this.#setListener('close', fn);
  }

  get onmessage(): Listener {
    brandCheck(this);
    return this.#events.message;
  }

  set onmessage(fn: Listener) {
    brandCheck(this);
    this.#setListener('message', fn);
  }

  get binaryType(): 'blob' | 'arraybuffer' {
    brandCheck(this);
    return this.#binaryType;
  }

  set binaryType(type: unknown) {
    brandCheck(this);
    this.#binaryType = type === 'arraybuffer' ? type : 'blob';
  }

  [kRef](): void {
    this.#refed = true;
    this.#handler.socket?.ref();
  }

  [kUnref](): void {
    this.#refed = false;
    this.#handler.socket?.unref();
  }

  #onConnectionEstablished(response: IncomingMessage, extensions: Map<string, string>): void {
    const { socket } = this.#handler;
    if (socket === null) return;
    if (!this.#refed) socket.unref();
    const parser = new ByteParser(this.#handler, extensions);
    parser.on('drain', () => socket.resume());
    parser.on('error', (error: Error) => failWebsocketConnection(this.#handler, null, error.message));
    this.#parser = parser;
    this.#sendQueue = new SendQueue(socket);
    this.#handler.readyState = OPEN;
    this.#extensions = headerOf(response, 'sec-websocket-extensions') ?? '';
    this.#protocol = headerOf(response, 'sec-websocket-protocol') ?? '';
    this.dispatchEvent(new Event('open'));
    if (openChannel.hasSubscribers) {
      openChannel.publish({
        address: socket.address(),
        protocol: this.#protocol,
        extensions: this.#extensions,
        websocket: this,
        handshakeResponse: { status: response.statusCode, statusText: response.statusMessage, headers: response.headers },
      });
    }
  }

  #onMessage(opcode: Opcode, bytes: Buffer): void {
    if (this.#handler.readyState !== OPEN) return;
    let data: string | Blob | ArrayBufferLike;
    if (opcode === Opcode.Text) {
      try {
        data = utf8Decode(bytes);
      } catch {
        failWebsocketConnection(this.#handler, 1007, 'Received invalid UTF-8 in text frame.');
        return;
      }
    } else if (this.#binaryType === 'blob') {
      data = new Blob([bytes]);
    } else {
      data = bytes.byteLength === bytes.buffer.byteLength ? bytes.buffer : new Uint8Array(bytes).buffer;
    }
    this.dispatchEvent(new MessageEvent('message', { origin: this.#url.origin, data }));
  }

  #onSocketClose(): void {
    const handler = this.#handler;
    const wasClean = handler.sentClose && handler.receivedClose;
    const info = this.#parser?.closingInfo;
    let code = 1005;
    let reason = '';
    if (info !== undefined && !info.error) {
      code = info.code ?? 1005;
      reason = info.reason;
    }
    handler.readyState = CLOSED;
    if (!handler.receivedClose) {
      code = 1006;
      this.dispatchEvent(new ErrorEvent('error', { error: new TypeError(reason) }));
    }
    this.dispatchEvent(new CloseEvent('close', { wasClean, code, reason }));
    if (closeChannel.hasSubscribers) closeChannel.publish({ websocket: this, code, reason });
  }
}

const states = {
  CONNECTING: { __proto__: null, value: CONNECTING, enumerable: true, writable: false, configurable: false },
  OPEN: { __proto__: null, value: OPEN, enumerable: true, writable: false, configurable: false },
  CLOSING: { __proto__: null, value: CLOSING, enumerable: true, writable: false, configurable: false },
  CLOSED: { __proto__: null, value: CLOSED, enumerable: true, writable: false, configurable: false },
};
ObjectDefineProperties(WebSocket, states);
ObjectDefineProperties(WebSocket.prototype, {
  ...states,
  url: kEnumerableProperty,
  readyState: kEnumerableProperty,
  bufferedAmount: kEnumerableProperty,
  onopen: kEnumerableProperty,
  onerror: kEnumerableProperty,
  onclose: kEnumerableProperty,
  close: kEnumerableProperty,
  onmessage: kEnumerableProperty,
  binaryType: kEnumerableProperty,
  send: kEnumerableProperty,
  extensions: kEnumerableProperty,
  protocol: kEnumerableProperty,
});
defineToStringTag(WebSocket, 'WebSocket');

export default { WebSocket };
