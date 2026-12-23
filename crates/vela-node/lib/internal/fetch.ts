// Web Fetch API globals (`Headers`, `Request`, `Response`, `FormData`, `fetch`) for Vela.

import { customInspectSymbol, defineToStringTag, makeEnumerable } from 'node:internal/util';
import http from 'node:http';
import https from 'node:https';
import { resolveObjectURL, URL } from 'node:internal/url';
import { Blob } from 'node:internal/blob';
import { AbortController, AbortSignal } from 'node:internal/abort_controller';
import { inspect } from 'node:util';
import { codes } from 'node:internal/errors';
import { ReadableStream } from 'node:internal/webstreams/readablestream';

const {
  ArrayIsArray,
  ArrayPrototypePush,
  FunctionPrototypeCall,
  IteratorPrototype,
  ObjectCreate,
  ObjectDefineProperties,
  ObjectDefineProperty,
  ObjectGetOwnPropertyDescriptor,
  ReflectOwnKeys,
  SafeWeakMap,
  SymbolIterator,
  StringPrototypeReplace,
  SymbolToStringTag,
} = primordials;
const { ERR_INVALID_THIS } = codes;

interface InspectOptions {
  depth?: number | null;
}

// `Name { ... }`, as undici's classes show.
function inspectAs(name: string, shown: object, depth: number, options: InspectOptions): string {
  if (depth < 0) return `[${name}]`;
  const text = inspect(shown, { ...options, depth: options.depth == null ? null : options.depth - 1 });
  return `${name} ${StringPrototypeReplace(text, '[Object: null prototype] ', '')}`;
}

type HeadersInit = Headers | [string, string][] | Record<string, string>;

let isHeaders: (value: unknown) => value is Headers;
let headerList: (headers: Headers) => Array<[string, string]>;

export class Headers {
  #entries: Array<[string, string]> = [];

  static {
    isHeaders = (value: unknown): value is Headers =>
      typeof value === 'object' && value !== null && #entries in value;
    headerList = (headers) => headers.#combined();
  }

  constructor(init: HeadersInit | undefined = undefined) {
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

  [customInspectSymbol](depth: number, options: InspectOptions): string {
    const shown = Object.create(null) as Record<string, string>;
    for (let i = 0; i < this.#entries.length; i++) {
      const { 0: name, 1: value } = this.#entries[i];
      shown[name] = name in shown ? `${shown[name]}, ${value}` : value;
    }
    return inspectAs('Headers', shown, depth, options);
  }
}

let formList: (form: FormData) => Array<[string, unknown]>;

export class FormData {
  #entries: Array<[string, unknown]> = [];

  static {
    formList = (form) => form.#entries;
  }

  append(name: string, value: unknown): void {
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

  set(name: string, value: unknown): void {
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

  [customInspectSymbol](depth: number, options: InspectOptions): string {
    const shown: Record<string, unknown> = { __proto__: null } as Record<string, unknown>;
    for (let i = 0; i < this.#entries.length; i++) {
      const { 0: name, 1: value } = this.#entries[i];
      if (!(name in shown)) shown[name] = value;
      else if (ArrayIsArray(shown[name])) ArrayPrototypePush(shown[name] as unknown[], value);
      else shown[name] = [shown[name], value];
    }
    return inspectAs('FormData', shown, depth, options);
  }
}

// `keys`, `values`, `entries`, `forEach` and `[Symbol.iterator]` of a list of pairs,
// as undici's `iteratorMixin` makes them: plain functions and one iterator prototype.
function iteratorMixin<T extends object, V>(
  name: string, target: { prototype: T }, listOf: (object: T) => Array<[string, V]>,
): void {
  type Kind = 'key' | 'value' | 'key+value';
  const iterators = new SafeWeakMap<object, { object: T; kind: Kind; index: number }>();
  const prototype = ObjectCreate(IteratorPrototype) as object;
  ObjectDefineProperties(prototype, {
    next: {
      __proto__: null,
      writable: true,
      enumerable: true,
      configurable: true,
      value: {
        next(this: object) {
          const state = iterators.get(this);
          if (state === undefined) throw new ERR_INVALID_THIS(`${name} Iterator`);
          const list = listOf(state.object);
          if (state.index >= list.length) return { value: undefined, done: true };
          const { 0: key, 1: value } = list[state.index++];
          return {
            value: state.kind === 'key' ? key : state.kind === 'value' ? value : [key, value],
            done: false,
          };
        },
      }.next,
    },
    [SymbolToStringTag]: { __proto__: null, value: `${name} Iterator`, configurable: true },
  });
  const iterate = (object: T, kind: Kind): IterableIterator<unknown> => {
    listOf(object);
    const iterator = ObjectCreate(prototype) as IterableIterator<unknown>;
    iterators.set(iterator, { object, kind, index: 0 });
    return iterator;
  };
  // Plain functions, so that each has the `prototype` Node's has.
  const keys = function keys(this: T) { return iterate(this, 'key'); };
  const values = function values(this: T) { return iterate(this, 'value'); };
  const entries = function entries(this: T) { return iterate(this, 'key+value'); };
  const forEach = function forEach(this: T, callbackfn: Function, thisArg: unknown = globalThis) {
    listOf(this);
    if (typeof callbackfn !== 'function') {
      throw new TypeError(`Failed to execute 'forEach' on '${name}': parameter 1 is not of type 'Function'.`);
    }
    // The list is read again at each step, as the callback may change it.
    for (let i = 0; i < listOf(this).length; i++) {
      const { 0: key, 1: value } = listOf(this)[i];
      FunctionPrototypeCall(callbackfn, thisArg, value, key, this);
    }
  };
  ObjectDefineProperties(target.prototype, {
    keys: { __proto__: null, value: keys, writable: true, enumerable: true, configurable: true },
    values: { __proto__: null, value: values, writable: true, enumerable: true, configurable: true },
    entries: { __proto__: null, value: entries, writable: true, enumerable: true, configurable: true },
    forEach: { __proto__: null, value: forEach, writable: true, enumerable: true, configurable: true },
    [SymbolIterator]: { __proto__: null, value: entries, writable: true, enumerable: false, configurable: true },
  });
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

class Body {
  _bytes: Uint8Array | null = null;
  _stream: ReadableStream | null = null;
  _used = false;

  init(body: unknown): void {
    if (body === null || body === undefined) {
      this._bytes = null;
      this._stream = null;
    } else if (body instanceof ReadableStream) {
      this._stream = body;
      this._bytes = null;
    } else {
      this._bytes = bodyToBytes(body);
      this._stream = null;
    }
  }

  stream(): ReadableStream | null {
    if (this._stream) return this._stream;
    if (this._bytes === null) return null;
    const bytes = this._bytes;
    this._stream = new ReadableStream<unknown>({
      start(controller) {
        controller.enqueue(bytes);
        controller.close();
      },
    });
    return this._stream;
  }

  async bytes(): Promise<Uint8Array> {
    if (this._used) throw new TypeError('Body has already been consumed');
    this._used = true;
    if (this._stream) {
      return readStreamToBytes(this._stream);
    }
    return this._bytes ?? new Uint8Array(0);
  }

}

let requestBody: (value: unknown) => Body;
let responseBody: (value: unknown) => Body;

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

export class Request {
  #body = new Body();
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

  static {
    requestBody = (value) => {
      if (typeof value !== 'object' || value === null || !(#body in value)) throw new ERR_INVALID_THIS('Request');
      return value.#body;
    };
  }

  constructor(input: string | URL | Request, init: RequestInit | undefined = undefined) {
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
        this.#body.init(init.body);
      } else {
        this.#body._bytes = input.#body._bytes;
        this.#body._stream = input.#body._stream;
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
        this.#body.init(init.body);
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
  get isReloadNavigation(): boolean { this.#url; return false; }
  get isHistoryNavigation(): boolean { this.#url; return false; }
  get duplex(): string { this.#url; return 'half'; }

  clone(): Request {
    return new Request(this);
  }

  [customInspectSymbol](depth: number, options: InspectOptions): string {
    return inspectAs('Request', {
      method: this.#method,
      url: this.#url,
      headers: this.#headers,
      destination: this.#destination,
      referrer: this.#referrer,
      referrerPolicy: this.#referrerPolicy,
      mode: this.#mode,
      credentials: this.#credentials,
      cache: this.#cache,
      redirect: this.#redirect,
      integrity: this.#integrity,
      keepalive: this.#keepalive,
      isReloadNavigation: false,
      isHistoryNavigation: false,
      signal: this.#signal,
    }, depth, options);
  }
}

export interface ResponseInit {
  status?: number;
  statusText?: string;
  headers?: HeadersInit;
}

let setMeta: (response: Response, url: string, redirected: boolean, type: string) => void;

export class Response {
  #body = new Body();
  #status: number;
  #statusText: string;
  #headers: Headers;
  #url: string;
  #redirected: boolean;
  #type: string;

  static {
    responseBody = (value) => {
      if (typeof value !== 'object' || value === null || !(#body in value)) throw new ERR_INVALID_THIS('Response');
      return value.#body;
    };
    setMeta = (response, url, redirected, type) => {
      response.#url = url;
      response.#redirected = redirected;
      response.#type = type;
    };
  }

  constructor(body: unknown = undefined, init: ResponseInit | undefined = undefined) {
    this.#status = init?.status ?? 200;
    this.#statusText = init?.statusText ?? '';
    this.#headers = new Headers(init?.headers);
    this.#url = '';
    this.#redirected = false;
    this.#type = 'default';
    if (body !== undefined && body !== null) {
      this.#body.init(body);
    }
  }

  get status(): number { return this.#status; }
  get statusText(): string { return this.#statusText; }
  get ok(): boolean { return this.#status >= 200 && this.#status < 300; }
  get headers(): Headers { return this.#headers; }
  get url(): string { return this.#url; }
  get redirected(): boolean { return this.#redirected; }
  get type(): string { return this.#type; }

  clone(): Response {
    const res = new Response(this.#body._bytes, {
      status: this.#status,
      statusText: this.#statusText,
      headers: this.#headers,
    });
    setMeta(res, this.#url, this.#redirected, this.#type);
    return res;
  }

  static error(): Response {
    const res = new Response(null, { status: 0, statusText: '' });
    setMeta(res, '', false, 'error');
    return res;
  }

  static redirect(url: string | URL, status = 302): Response {
    const res = new Response(null, { status, headers: { location: String(url) } });
    return res;
  }

  static json(data: unknown, init: ResponseInit | undefined = undefined): Response {
    const headers = new Headers(init?.headers);
    if (!headers.has('content-type')) {
      headers.set('content-type', 'application/json');
    }
    return new Response(JSON.stringify(data), { ...init, headers });
  }

  [customInspectSymbol](depth: number, options: InspectOptions): string {
    return inspectAs('Response', {
      status: this.#status,
      statusText: this.#statusText,
      headers: this.#headers,
      body: this.#body.stream(),
      bodyUsed: this.#body._used,
      ok: this.#status >= 200 && this.#status < 300,
      redirected: this.#redirected,
      type: this.#type,
      url: this.#url,
    }, depth, options);
  }
}

// What the class declarations get from `iteratorMixin` and `mixinBody`.
export interface Headers {
  [Symbol.iterator](): IterableIterator<[string, string]>;
}
interface BodyMixin {
  readonly body: ReadableStream | null;
  readonly bodyUsed: boolean;
  blob(): Promise<Blob>;
  arrayBuffer(): Promise<ArrayBuffer>;
  text(): Promise<string>;
  json(): Promise<unknown>;
  formData(): Promise<FormData>;
  bytes(): Promise<Uint8Array>;
  textStream(): ReadableStream;
}
export interface Request extends BodyMixin {}
export interface Response extends BodyMixin {}

// The body's members, which each of `Request` and `Response` has as its own, as
// undici's `mixinBody` does.
function mixinBody(target: { prototype: object }, bodyOf: (value: unknown) => Body, typed: boolean): void {
  const read = (value: unknown): Promise<Uint8Array> => bodyOf(value).bytes();
  const readText = async (value: unknown): Promise<string> => {
    const u8 = await read(value);
    return Buffer.from(u8.buffer, u8.byteOffset, u8.byteLength).toString('utf8');
  };
  const mixin: BodyMixin & ThisType<Response> = {
    get body(): ReadableStream | null {
      return bodyOf(this).stream();
    },
    get bodyUsed(): boolean {
      return bodyOf(this)._used;
    },
    async blob(): Promise<Blob> {
      const u8 = await read(this);
      // A response's blob has its content type.
      return typed ? new Blob([u8], { type: this.headers.get('content-type') ?? '' }) : new Blob([u8]);
    },
    async arrayBuffer(): Promise<ArrayBuffer> {
      const u8 = await read(this);
      const copy = new Uint8Array(u8.byteLength);
      copy.set(u8);
      return copy.buffer;
    },
    text(): Promise<string> {
      return readText(this);
    },
    async json(): Promise<unknown> {
      return JSON.parse(await readText(this));
    },
    async formData(): Promise<FormData> {
      const params = new URLSearchParams(await readText(this));
      const fd = new FormData();
      for (const [k, v] of params) {
        fd.append(k, v);
      }
      return fd;
    },
    bytes(): Promise<Uint8Array> {
      return read(this);
    },
    textStream(): ReadableStream {
      const body = bodyOf(this);
      const stream = body.stream() ?? new ReadableStream<unknown>({ start(controller) { controller.close(); } });
      body._used = true;
      const { TextDecoderStream } = require('node:stream/web') as { TextDecoderStream: new () => Parameters<ReadableStream['pipeThrough']>[0] };
      return stream.pipeThrough(new TextDecoderStream()) as ReadableStream;
    },
  };
  const names = ReflectOwnKeys(mixin) as string[];
  for (let i = 0; i < names.length; i++) {
    const desc = ObjectGetOwnPropertyDescriptor(mixin, names[i]) as PropertyDescriptor;
    ObjectDefineProperty(target.prototype, names[i], desc);
  }
}

export function fetch(input: string | URL | Request, init: RequestInit | undefined = undefined): Promise<Response> {
  return fetchResponse(input, init);
}

async function fetchResponse(input: string | URL | Request, init: RequestInit | undefined): Promise<Response> {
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
    setMeta(response, req.url, false, 'basic');
    return response;
  }
  const transport = parsed.protocol === 'https:' ? https : http;
  const reqHeaders: Record<string, string> = {};
  for (const [k, v] of req.headers) {
    reqHeaders[k] = v;
  }
  const body = requestBody(req);
  const bodyBytes = body._bytes ?? (body._stream ? await readStreamToBytes(body._stream) : null);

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
          setMeta(response, req.url, false, 'basic');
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

iteratorMixin('Headers', Headers, headerList);
iteratorMixin('FormData', FormData, formList);
mixinBody(Request, requestBody, false);
mixinBody(Response, responseBody, true);

defineToStringTag(Headers, 'Headers');
defineToStringTag(FormData, 'FormData');
defineToStringTag(Request, 'Request');
defineToStringTag(Response, 'Response');

makeEnumerable(Headers.prototype, ['append', 'delete', 'get', 'getSetCookie', 'has', 'set']);
makeEnumerable(FormData.prototype, ['append', 'delete', 'get', 'getAll', 'has', 'set']);
makeEnumerable(Request.prototype, [
  'cache', 'clone', 'credentials', 'destination', 'duplex', 'headers', 'integrity', 'isHistoryNavigation',
  'isReloadNavigation', 'keepalive', 'method', 'mode', 'redirect', 'referrer', 'referrerPolicy', 'signal', 'url',
]);
ObjectDefineProperty(Request.prototype, 'attribute', { __proto__: null, enumerable: true });
makeEnumerable(Response, ['error', 'json', 'redirect']);
makeEnumerable(Response.prototype, ['clone', 'headers', 'ok', 'redirected', 'status', 'statusText', 'type', 'url']);

export { isHeaders };
export default { Headers, Request, Response, FormData, fetch };
