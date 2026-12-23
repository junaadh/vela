// Web Fetch API globals (`Headers`, `Request`, `Response`, `FormData`, `fetch`) for Vela.

import { defineToStringTag, makeEnumerable } from 'node:internal/util';
import http from 'node:http';
import https from 'node:https';
import { resolveObjectURL, URL } from 'node:internal/url';
import { Blob } from 'node:internal/blob';
import { AbortController, AbortSignal } from 'node:internal/abort_controller';
import { ReadableStream } from 'node:internal/webstreams/readablestream';

type HeadersInit = Headers | [string, string][] | Record<string, string>;

let isHeaders: (value: unknown) => value is Headers;

export class Headers {
  #entries: Array<[string, string]> = [];

  static {
    isHeaders = (value: unknown): value is Headers =>
      typeof value === 'object' && value !== null && #entries in value;
  }

  constructor(init?: HeadersInit) {
    if (!init) return;
    if (init instanceof Headers) {
      for (const [k, v] of init) {
        this.append(k, v);
      }
    } else if (Array.isArray(init)) {
      for (let i = 0; i < init.length; i++) {
        const pair = init[i];
        if (!Array.isArray(pair) || pair.length !== 2) {
          throw new TypeError('Headers: invalid sequence entry');
        }
        this.append(String(pair[0]), String(pair[1]));
      }
    } else if (typeof init === 'object') {
      const keys = Object.keys(init);
      for (let i = 0; i < keys.length; i++) {
        const k = keys[i];
        this.append(k, String((init as Record<string, unknown>)[k]));
      }
    }
  }

  append(name: string, value: string): void {
    const k = String(name).toLowerCase();
    const v = String(value).trim();
    this.#entries.push([k, v]);
  }

  delete(name: string): void {
    const k = String(name).toLowerCase();
    this.#entries = this.#entries.filter(([ek]) => ek !== k);
  }

  get(name: string): string | null {
    const k = String(name).toLowerCase();
    const vals: string[] = [];
    for (let i = 0; i < this.#entries.length; i++) {
      if (this.#entries[i][0] === k) {
        vals.push(this.#entries[i][1]);
      }
    }
    return vals.length > 0 ? vals.join(', ') : null;
  }

  getSetCookie(): string[] {
    const out: string[] = [];
    for (let i = 0; i < this.#entries.length; i++) {
      if (this.#entries[i][0] === 'set-cookie') {
        out.push(this.#entries[i][1]);
      }
    }
    return out;
  }

  has(name: string): boolean {
    const k = String(name).toLowerCase();
    for (let i = 0; i < this.#entries.length; i++) {
      if (this.#entries[i][0] === k) return true;
    }
    return false;
  }

  set(name: string, value: string): void {
    const k = String(name).toLowerCase();
    const v = String(value).trim();
    let replaced = false;
    const next: Array<[string, string]> = [];
    for (let i = 0; i < this.#entries.length; i++) {
      if (this.#entries[i][0] === k) {
        if (!replaced) {
          next.push([k, v]);
          replaced = true;
        }
      } else {
        next.push(this.#entries[i]);
      }
    }
    if (!replaced) next.push([k, v]);
    this.#entries = next;
  }

  #combined(): Array<[string, string]> {
    const map = new Map<string, string[]>();
    const setCookies: string[] = [];
    for (let i = 0; i < this.#entries.length; i++) {
      const [k, v] = this.#entries[i];
      if (k === 'set-cookie') {
        setCookies.push(v);
      } else {
        let arr = map.get(k);
        if (!arr) {
          arr = [];
          map.set(k, arr);
        }
        arr.push(v);
      }
    }
    const keys = Array.from(map.keys()).sort();
    const out: Array<[string, string]> = [];
    for (let i = 0; i < keys.length; i++) {
      const k = keys[i];
      out.push([k, map.get(k)!.join(', ')]);
    }
    for (let i = 0; i < setCookies.length; i++) {
      out.push(['set-cookie', setCookies[i]]);
    }
    return out;
  }

  forEach(callback: (value: string, key: string, parent: Headers) => void, thisArg?: unknown): void {
    const list = this.#combined();
    for (let i = 0; i < list.length; i++) {
      callback.call(thisArg, list[i][1], list[i][0], this);
    }
  }

  *entries(): IterableIterator<[string, string]> {
    const list = this.#combined();
    for (let i = 0; i < list.length; i++) {
      yield list[i];
    }
  }

  *keys(): IterableIterator<string> {
    const list = this.#combined();
    for (let i = 0; i < list.length; i++) {
      yield list[i][0];
    }
  }

  *values(): IterableIterator<string> {
    const list = this.#combined();
    for (let i = 0; i < list.length; i++) {
      yield list[i][1];
    }
  }

  [Symbol.iterator](): IterableIterator<[string, string]> {
    return this.entries();
  }
}

export class FormData {
  #entries: Array<[string, unknown]> = [];

  append(name: string, value: unknown, _filename?: string): void {
    this.#entries.push([String(name), typeof value === 'object' && value !== null ? value : String(value)]);
  }

  delete(name: string): void {
    const k = String(name);
    this.#entries = this.#entries.filter(([ek]) => ek !== k);
  }

  get(name: string): unknown {
    const k = String(name);
    for (let i = 0; i < this.#entries.length; i++) {
      if (this.#entries[i][0] === k) return this.#entries[i][1];
    }
    return null;
  }

  getAll(name: string): unknown[] {
    const k = String(name);
    const out: unknown[] = [];
    for (let i = 0; i < this.#entries.length; i++) {
      if (this.#entries[i][0] === k) out.push(this.#entries[i][1]);
    }
    return out;
  }

  has(name: string): boolean {
    const k = String(name);
    for (let i = 0; i < this.#entries.length; i++) {
      if (this.#entries[i][0] === k) return true;
    }
    return false;
  }

  set(name: string, value: unknown, _filename?: string): void {
    const k = String(name);
    const v = typeof value === 'object' && value !== null ? value : String(value);
    let replaced = false;
    const next: Array<[string, unknown]> = [];
    for (let i = 0; i < this.#entries.length; i++) {
      if (this.#entries[i][0] === k) {
        if (!replaced) {
          next.push([k, v]);
          replaced = true;
        }
      } else {
        next.push(this.#entries[i]);
      }
    }
    if (!replaced) next.push([k, v]);
    this.#entries = next;
  }

  forEach(callback: (value: unknown, key: string, parent: FormData) => void, thisArg?: unknown): void {
    for (let i = 0; i < this.#entries.length; i++) {
      callback.call(thisArg, this.#entries[i][1], this.#entries[i][0], this);
    }
  }

  *entries(): IterableIterator<[string, unknown]> {
    for (let i = 0; i < this.#entries.length; i++) yield this.#entries[i];
  }

  *keys(): IterableIterator<string> {
    for (let i = 0; i < this.#entries.length; i++) yield this.#entries[i][0];
  }

  *values(): IterableIterator<unknown> {
    for (let i = 0; i < this.#entries.length; i++) yield this.#entries[i][1];
  }

  [Symbol.iterator](): IterableIterator<[string, unknown]> {
    return this.entries();
  }
}

function bodyToBytes(body: unknown): Uint8Array | null {
  if (body === null || body === undefined) return null;
  if (typeof body === 'string') {
    return new Uint8Array(Buffer.from(body, 'utf8'));
  }
  if (body instanceof Uint8Array) {
    return new Uint8Array(body.buffer, body.byteOffset, body.byteLength);
  }
  if (ArrayBuffer.isView(body)) {
    return new Uint8Array(body.buffer, body.byteOffset, body.byteLength);
  }
  if (body instanceof ArrayBuffer) {
    return new Uint8Array(body);
  }
  if (body instanceof URLSearchParams) {
    return new Uint8Array(Buffer.from(body.toString(), 'utf8'));
  }
  return new Uint8Array(Buffer.from(String(body), 'utf8'));
}

async function readStreamToBytes(stream: ReadableStream): Promise<Uint8Array> {
  const reader = stream.getReader();
  const chunks: Uint8Array[] = [];
  let total = 0;
  while (true) {
    const { done, value } = await reader.read();
    if (done) break;
    if (value instanceof Uint8Array) {
      chunks.push(value);
      total += value.byteLength;
    } else if (typeof value === 'string') {
      const b = new Uint8Array(Buffer.from(value, 'utf8'));
      chunks.push(b);
      total += b.byteLength;
    }
  }
  const out = new Uint8Array(total);
  let offset = 0;
  for (let i = 0; i < chunks.length; i++) {
    out.set(chunks[i], offset);
    offset += chunks[i].byteLength;
  }
  return out;
}

class BodyBase {
  _bodyBytes: Uint8Array | null = null;
  _bodyStream: ReadableStream | null = null;
  _bodyUsed = false;

  _initBody(body: unknown): void {
    if (body === null || body === undefined) {
      this._bodyBytes = null;
      this._bodyStream = null;
    } else if (body instanceof ReadableStream) {
      this._bodyStream = body;
      this._bodyBytes = null;
    } else {
      this._bodyBytes = bodyToBytes(body);
      this._bodyStream = null;
    }
  }

  get body(): ReadableStream | null {
    if (this._bodyStream) return this._bodyStream;
    if (this._bodyBytes === null) return null;
    const bytes = this._bodyBytes;
    this._bodyStream = new ReadableStream<unknown>({
      start(controller) {
        controller.enqueue(bytes);
        controller.close();
      },
    });
    return this._bodyStream;
  }

  get bodyUsed(): boolean {
    return this._bodyUsed;
  }

  async bytes(): Promise<Uint8Array> {
    if (this._bodyUsed) throw new TypeError('Body has already been consumed');
    this._bodyUsed = true;
    if (this._bodyStream) {
      return readStreamToBytes(this._bodyStream);
    }
    return this._bodyBytes ?? new Uint8Array(0);
  }

  async arrayBuffer(): Promise<ArrayBuffer> {
    const u8 = await this.bytes();
    const copy = new Uint8Array(u8.byteLength);
    copy.set(u8);
    return copy.buffer;
  }

  async text(): Promise<string> {
    const u8 = await this.bytes();
    return Buffer.from(u8.buffer, u8.byteOffset, u8.byteLength).toString('utf8');
  }

  async json(): Promise<unknown> {
    return JSON.parse(await this.text());
  }

  async blob(): Promise<Blob> {
    const u8 = await this.bytes();
    return new Blob([u8]);
  }

  async formData(): Promise<FormData> {
    const text = await this.text();
    const fd = new FormData();
    const params = new URLSearchParams(text);
    for (const [k, v] of params) {
      fd.append(k, v);
    }
    return fd;
  }
}

export interface RequestInit {
  method?: string;
  headers?: HeadersInit;
  body?: unknown;
  redirect?: string;
  signal?: AbortSignal | null;
  cache?: string;
  credentials?: string;
  integrity?: string;
  keepalive?: boolean;
  mode?: string;
  referrer?: string;
  referrerPolicy?: string;
  duplex?: string;
}

export class Request extends BodyBase {
  #url: string;
  #method: string;
  #headers: Headers;
  #signal: AbortSignal;
  #cache: string;
  #credentials: string;
  #destination: string;
  #integrity: string;
  #keepalive: boolean;
  #mode: string;
  #redirect: string;
  #referrer: string;
  #referrerPolicy: string;

  constructor(input: string | URL | Request, init?: RequestInit) {
    super();
    if (input instanceof Request) {
      this.#url = input.url;
      this.#method = (init?.method ?? input.method).toUpperCase();
      this.#headers = new Headers(init?.headers ?? input.headers);
      this.#signal = init?.signal ?? input.signal;
      this.#cache = init?.cache ?? input.cache;
      this.#credentials = init?.credentials ?? input.credentials;
      this.#destination = input.destination;
      this.#integrity = init?.integrity ?? input.integrity;
      this.#keepalive = init?.keepalive ?? input.keepalive;
      this.#mode = init?.mode ?? input.mode;
      this.#redirect = init?.redirect ?? input.redirect;
      this.#referrer = init?.referrer ?? input.referrer;
      this.#referrerPolicy = init?.referrerPolicy ?? input.referrerPolicy;
      if (init && 'body' in init) {
        this._initBody(init.body);
      } else {
        this._bodyBytes = input._bodyBytes;
        this._bodyStream = input._bodyStream;
      }
    } else {
      this.#url = input instanceof URL ? input.href : String(input);
      this.#method = (init?.method ?? 'GET').toUpperCase();
      this.#headers = new Headers(init?.headers);
      this.#signal = init?.signal ?? new AbortController().signal;
      this.#cache = init?.cache ?? 'default';
      this.#credentials = init?.credentials ?? 'same-origin';
      this.#destination = '';
      this.#integrity = init?.integrity ?? '';
      this.#keepalive = Boolean(init?.keepalive);
      this.#mode = init?.mode ?? 'cors';
      this.#redirect = init?.redirect ?? 'follow';
      this.#referrer = init?.referrer ?? 'about:client';
      this.#referrerPolicy = init?.referrerPolicy ?? '';
      if (init && 'body' in init && init.body !== undefined && init.body !== null) {
        this._initBody(init.body);
      }
    }
  }

  get url(): string { return this.#url; }
  get method(): string { return this.#method; }
  get headers(): Headers { return this.#headers; }
  get signal(): AbortSignal { return this.#signal; }
  get cache(): string { return this.#cache; }
  get credentials(): string { return this.#credentials; }
  get destination(): string { return this.#destination; }
  get integrity(): string { return this.#integrity; }
  get keepalive(): boolean { return this.#keepalive; }
  get mode(): string { return this.#mode; }
  get redirect(): string { return this.#redirect; }
  get referrer(): string { return this.#referrer; }
  get referrerPolicy(): string { return this.#referrerPolicy; }

  clone(): Request {
    return new Request(this);
  }
}

export interface ResponseInit {
  status?: number;
  statusText?: string;
  headers?: HeadersInit;
}

export class Response extends BodyBase {
  #status: number;
  #statusText: string;
  #headers: Headers;
  #url: string;
  #redirected: boolean;
  #type: string;

  constructor(body?: unknown, init?: ResponseInit) {
    super();
    this.#status = init?.status ?? 200;
    this.#statusText = init?.statusText ?? '';
    this.#headers = new Headers(init?.headers);
    this.#url = '';
    this.#redirected = false;
    this.#type = 'default';
    if (body !== undefined && body !== null) {
      this._initBody(body);
    }
  }

  get status(): number { return this.#status; }
  get statusText(): string { return this.#statusText; }
  get ok(): boolean { return this.#status >= 200 && this.#status < 300; }
  get headers(): Headers { return this.#headers; }
  get url(): string { return this.#url; }
  get redirected(): boolean { return this.#redirected; }
  get type(): string { return this.#type; }

  _setMeta(url: string, redirected: boolean, type: string): void {
    this.#url = url;
    this.#redirected = redirected;
    this.#type = type;
  }

  override async blob(): Promise<Blob> {
    const u8 = await this.bytes();
    return new Blob([u8], { type: this.headers.get('content-type') ?? '' });
  }

  clone(): Response {
    const res = new Response(this._bodyBytes, {
      status: this.#status,
      statusText: this.#statusText,
      headers: this.#headers,
    });
    res._setMeta(this.#url, this.#redirected, this.#type);
    return res;
  }

  static error(): Response {
    const res = new Response(null, { status: 0, statusText: '' });
    res._setMeta('', false, 'error');
    return res;
  }

  static redirect(url: string | URL, status = 302): Response {
    const res = new Response(null, { status, headers: { location: String(url) } });
    return res;
  }

  static json(data: unknown, init?: ResponseInit): Response {
    const headers = new Headers(init?.headers);
    if (!headers.has('content-type')) {
      headers.set('content-type', 'application/json');
    }
    return new Response(JSON.stringify(data), { ...init, headers });
  }

}

export async function fetch(input: string | URL | Request, init?: RequestInit): Promise<Response> {
  const req = input instanceof Request && !init ? input : new Request(input, init);
  const parsed = new URL(req.url);
  if (parsed.protocol === 'blob:') {
    const blob = resolveObjectURL(req.url);
    if (blob === undefined) {
      throw new TypeError('fetch failed', { cause: new Error('invalid blob URL') });
    }
    const bytes = new Uint8Array(await blob.arrayBuffer());
    const headers = new Headers();
    if (blob.type !== '') headers.set('content-type', blob.type);
    const response = new Response(bytes, { status: 200, headers });
    response._setMeta(req.url, false, 'basic');
    return response;
  }
  const transport = parsed.protocol === 'https:' ? https : http;
  const reqHeaders: Record<string, string> = {};
  for (const [k, v] of req.headers) {
    reqHeaders[k] = v;
  }
  const bodyBytes = req._bodyBytes ?? (req._bodyStream ? await readStreamToBytes(req._bodyStream) : null);

  return new Promise<Response>((resolve, reject) => {
    const clientReq = transport.request(
      req.url,
      {
        method: req.method,
        headers: reqHeaders,
      },
      (res) => {
        const chunks: Buffer[] = [];
        res.on('data', (chunk: Buffer | string) => {
          chunks.push(typeof chunk === 'string' ? Buffer.from(chunk) : chunk);
        });
        res.on('end', () => {
          const buf = Buffer.concat(chunks);
          const hdrs = new Headers();
          const raw = res.headers as Record<string, string | string[] | undefined>;
          const keys = Object.keys(raw);
          for (let i = 0; i < keys.length; i++) {
            const k = keys[i];
            const v = raw[k];
            if (Array.isArray(v)) {
              for (let j = 0; j < v.length; j++) hdrs.append(k, v[j]);
            } else if (v !== undefined) {
              hdrs.append(k, v);
            }
          }
          const response = new Response(new Uint8Array(buf.buffer, buf.byteOffset, buf.byteLength), {
            status: res.statusCode ?? 200,
            statusText: res.statusMessage ?? '',
            headers: hdrs,
          });
          response._setMeta(req.url, false, 'basic');
          resolve(response);
        });
        res.on('error', (err: Error) => reject(new TypeError('fetch failed', { cause: err })));
      },
    );
    clientReq.on('error', (err: Error) => reject(new TypeError('fetch failed', { cause: err })));
    if (bodyBytes && bodyBytes.byteLength > 0) {
      clientReq.write(Buffer.from(bodyBytes.buffer, bodyBytes.byteOffset, bodyBytes.byteLength));
    }
    clientReq.end();
  });
}

const { ObjectDefineProperty, ObjectGetOwnPropertyDescriptor, ObjectPrototypeHasOwnProperty } = primordials;

// The body's members are each class's own, as Web IDL's mixins are.
function ownBody(proto: object): void {
  const names = ['body', 'bodyUsed', 'arrayBuffer', 'blob', 'bytes', 'formData', 'json', 'text'];
  for (let i = 0; i < names.length; i++) {
    if (ObjectPrototypeHasOwnProperty(proto, names[i])) continue;
    const desc = ObjectGetOwnPropertyDescriptor(BodyBase.prototype, names[i]);
    if (desc !== undefined) ObjectDefineProperty(proto, names[i], desc);
  }
}

ownBody(Request.prototype);
ownBody(Response.prototype);

defineToStringTag(Headers, 'Headers');
defineToStringTag(FormData, 'FormData');
defineToStringTag(Request, 'Request');
defineToStringTag(Response, 'Response');

makeEnumerable(Headers.prototype, ['append', 'delete', 'entries', 'forEach', 'get', 'getSetCookie', 'has', 'keys', 'set', 'values']);
makeEnumerable(FormData.prototype, ['append', 'delete', 'entries', 'forEach', 'get', 'getAll', 'has', 'keys', 'set', 'values']);
makeEnumerable(Request.prototype, [
  'arrayBuffer', 'blob', 'body', 'bodyUsed', 'bytes', 'cache', 'clone', 'credentials', 'destination',
  'formData', 'headers', 'integrity', 'json', 'keepalive', 'method', 'mode', 'redirect', 'referrer',
  'referrerPolicy', 'signal', 'text', 'url',
]);
makeEnumerable(Response, ['error', 'json', 'redirect']);
makeEnumerable(Response.prototype, [
  'arrayBuffer', 'blob', 'body', 'bodyUsed', 'bytes', 'clone', 'formData', 'headers', 'json', 'ok',
  'redirected', 'status', 'statusText', 'text', 'type', 'url',
]);

export { isHeaders };
export default { Headers, Request, Response, FormData, fetch };
