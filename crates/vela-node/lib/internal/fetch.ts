// Web Fetch API globals (`Headers`, `Request`, `Response`, `FormData`, `fetch`) for Vela.
// Ported from undici's lib/web/fetch, as bundled with Node.js v26.12.1 (MIT).

import { customInspectSymbol, defineToStringTag, makeEnumerable } from 'node:internal/util';
import { resolveObjectURL, URL, URLSearchParams } from 'node:internal/url';
import { Blob, File, blobBytes, isBlob } from 'node:internal/blob';
import { AbortController, AbortSignal } from 'node:internal/abort_controller';
import { MIMEType } from 'node:internal/mime';
import { refuseClones } from 'node:internal/uncloneable';
import { formatWithOptions, inspect } from 'node:internal/util/inspect';
import { TransformStream } from 'node:internal/webstreams/transformstream';
import { codes } from 'node:internal/errors';
import { isAnyArrayBuffer } from 'node:internal/util/types';
import { ReadableStream, type ReadableStreamDefaultReader } from 'node:internal/webstreams/readablestream';
import { now } from 'node:internal/perf/utils';
import type { FetchTimingInfo } from 'node:internal/perf/resource_timing';

const {
  ArrayIsArray,
  ArrayPrototypeIncludes,
  ArrayPrototypeJoin,
  ArrayPrototypePush,
  ArrayPrototypeSlice,
  ArrayPrototypeSort,
  FunctionPrototypeCall,
  IteratorPrototype,
  JSONParse,
  JSONStringify,
  MathFloor,
  MathRandom,
  Number,
  NumberIsNaN,
  ObjectAssign,
  ObjectCreate,
  ObjectDefineProperties,
  ObjectDefineProperty,
  ObjectGetOwnPropertyDescriptor,
  ObjectKeys,
  PromiseReject,
  ReflectOwnKeys,
  RegExpPrototypeExec,
  SafeMap,
  SafeSet,
  SafeWeakMap,
  String,
  StringPrototypeCharCodeAt,
  StringPrototypeIndexOf,
  StringPrototypePadStart,
  StringPrototypeReplace,
  StringPrototypeSlice,
  StringPrototypeSplit,
  StringPrototypeToLowerCase,
  StringPrototypeTrim,
  StringPrototypeToUpperCase,
  StringPrototypeToWellFormed,
  SymbolFor,
  SymbolIterator,
  SymbolToStringTag,
  Uint8Array,
  ArrayBufferIsView,
  Error,
  Promise,
  PromiseResolve,
  RangeError,
  TypeError,
  decodeURIComponent,
} = primordials;
const SymbolAsyncIterator: typeof Symbol.asyncIterator = primordials.SymbolAsyncIterator;
const { ERR_INVALID_THIS } = codes;

interface InspectOptions {
  depth?: number | null;
  colors?: boolean;
}

// ---------------------------------------------------------------------------
// Web IDL's checks, with undici's messages
// ---------------------------------------------------------------------------

function idlError(prefix: string | undefined, message: string): TypeError {
  return new TypeError(`${prefix}: ${message}`);
}

function brand(ok: boolean): void {
  if (!ok) {
    const error = new TypeError('Illegal invocation') as TypeError & { code: string };
    error.code = 'ERR_INVALID_THIS';
    throw error;
  }
}

function argumentCheck(length: number, min: number, prefix: string): void {
  if (length < min) {
    throw idlError(prefix, `${min} argument${min !== 1 ? 's' : ''} required, but${length ? ' only' : ''} ${length} found.`);
  }
}

// What a header value rarely has: controls, which it may not hold, and what no byte is.
const UNUSUAL = /[^\t\x20-\x7e\x80-\xff]/;

function toByteString(value: unknown, prefix: string, argument: string): string {
  if (typeof value === 'symbol') {
    throw idlError(prefix, `${argument} is a symbol, which cannot be converted to a ByteString.`);
  }
  const text = typeof value === 'string' ? value : String(value);
  if (RegExpPrototypeExec(UNUSUAL, text) === null) return text;
  for (let i = 0; i < text.length; i++) {
    const unit = StringPrototypeCharCodeAt(text, i);
    if (unit > 255) {
      throw new TypeError('Cannot convert argument to a ByteString because the character at ' +
        `index ${i} has a value of ${unit} which is greater than 255.`);
    }
  }
  return text;
}

function toUSVString(value: unknown): string {
  return StringPrototypeToWellFormed(typeof value === 'string' ? value : String(value));
}

/** The members of a dictionary argument; undefined and null give an empty one. */
function toDictionary(value: unknown): Record<string, unknown> {
  if (value === undefined || value === null) return ObjectCreate(null) as Record<string, unknown>;
  if (typeof value !== 'object' && typeof value !== 'function') {
    throw idlError(undefined, `Expected ${String(value)} to be one of: Null, Undefined, Object.`);
  }
  return value as Record<string, unknown>;
}

function toEnum(value: unknown, allowed: string[]): string {
  const text = String(value);
  if (!ArrayPrototypeIncludes(allowed, text)) {
    throw idlError(undefined, `${text} is not an accepted type. Expected one of ${ArrayPrototypeJoin(allowed, ', ')}.`);
  }
  return text;
}

// ---------------------------------------------------------------------------
// Headers
// ---------------------------------------------------------------------------

const NOT_TOKEN = /[^\^_`a-zA-Z\-0-9!#$%&'*+.|~]/;

function isToken(text: string): boolean {
  return text !== '' && RegExpPrototypeExec(NOT_TOKEN, text) === null;
}

function isHeaderValue(value: string): boolean {
  if (RegExpPrototypeExec(UNUSUAL, value) === null) return true;
  for (let i = 0; i < value.length; i++) {
    const unit = StringPrototypeCharCodeAt(value, i);
    if (unit === 0 || unit === 10 || unit === 13) return false;
  }
  return true;
}

function isHTTPWhitespace(unit: number): boolean {
  return unit === 10 || unit === 13 || unit === 9 || unit === 32;
}

function normalizeHeaderValue(value: string): string {
  let start = 0;
  let end = value.length;
  while (end > start && isHTTPWhitespace(StringPrototypeCharCodeAt(value, end - 1))) end--;
  while (end > start && isHTTPWhitespace(StringPrototypeCharCodeAt(value, start))) start++;
  return start === 0 && end === value.length ? value : StringPrototypeSlice(value, start, end);
}

function requireName(name: string, prefix: string): void {
  if (!isToken(name)) throw idlError(prefix, `"${name}" is an invalid header name.`);
}

function requireValue(value: string, prefix: string): void {
  if (!isHeaderValue(value)) throw idlError(prefix, `"${value}" is an invalid header value.`);
}

interface HeaderEntry {
  name: string;
  value: string;
}

/** The headers by lower-case name; each `set-cookie` value is also kept apart. */
class HeaderList {
  map = new SafeMap<string, HeaderEntry>();
  cookies: string[] = [];

  copy(): HeaderList {
    const list = new HeaderList();
    for (const { 0: lower, 1: entry } of this.map) list.map.set(lower, { name: entry.name, value: entry.value });
    list.cookies = ArrayPrototypeSlice(this.cookies);
    return list;
  }

  append(name: string, value: string): void {
    const lower = StringPrototypeToLowerCase(name);
    const entry = this.map.get(lower);
    if (entry === undefined) {
      this.map.set(lower, { name, value });
    } else {
      entry.value = `${entry.value}${lower === 'cookie' ? '; ' : ', '}${value}`;
    }
    if (lower === 'set-cookie') ArrayPrototypePush(this.cookies, value);
  }

  set(name: string, value: string): void {
    const lower = StringPrototypeToLowerCase(name);
    if (lower === 'set-cookie') this.cookies = [value];
    this.map.set(lower, { name, value });
  }

  delete(name: string): void {
    const lower = StringPrototypeToLowerCase(name);
    if (lower === 'set-cookie') this.cookies = [];
    this.map.delete(lower);
  }

  get(name: string): string | null {
    return this.map.get(StringPrototypeToLowerCase(name))?.value ?? null;
  }

  has(name: string): boolean {
    return this.map.has(StringPrototypeToLowerCase(name));
  }

  /** Sorted by name, each `set-cookie` on its own. */
  sorted(): Array<[string, string]> {
    const names: string[] = [];
    for (const { 0: lower } of this.map) ArrayPrototypePush(names, lower);
    ArrayPrototypeSort(names);
    const out: Array<[string, string]> = [];
    for (let i = 0; i < names.length; i++) {
      const name = names[i];
      if (name === 'set-cookie') {
        for (let j = 0; j < this.cookies.length; j++) ArrayPrototypePush(out, [name, this.cookies[j]]);
      } else {
        ArrayPrototypePush(out, [name, this.map.get(name)!.value]);
      }
    }
    return out;
  }

  /** The names as first written, for `inspect` and the request on the wire. */
  written(): Record<string, string> {
    const out: Record<string, string> = {};
    for (const { 1: entry } of this.map) {
      out[entry.name] = entry.value;
    }
    return out;
  }
}

type HeadersInit = Headers | [string, string][] | Record<string, string>;
type Guard = 'none' | 'immutable';

let isHeaders: (value: unknown) => value is Headers;
let listOfHeaders: (headers: Headers) => HeaderList;
let adoptHeaders: (headers: Headers, list: HeaderList, guard: Guard) => void;
let guardOf: (headers: Headers) => Guard;
let headerPairs: (headers: Headers) => Array<[string, string]>;

function appendHeader(list: HeaderList, guard: Guard, name: unknown, value: unknown): void {
  const prefix = 'Headers.append';
  const key = toByteString(name, prefix, 'name');
  const text = normalizeHeaderValue(toByteString(value, prefix, 'value'));
  requireName(key, prefix);
  requireValue(text, prefix);
  if (guard === 'immutable') throw new TypeError('immutable');
  list.append(key, text);
}

function isIterable(value: unknown): value is Iterable<unknown> {
  return typeof (value as { [SymbolIterator]: unknown })[SymbolIterator] === 'function';
}

const headersTypes = 'sequence<sequence<ByteString>>, record<ByteString, ByteString>';

// Web IDL's `HeadersInit`: a sequence of pairs, or a record.
function fillHeaders(list: HeaderList, guard: Guard, init: unknown): void {
  if (init === null || (typeof init !== 'object' && typeof init !== 'function')) {
    throw idlError('Headers constructor', `Argument 1 could not be converted to one of: ${headersTypes}.`);
  }
  if (isIterable(init)) {
    let index = 0;
    for (const pair of init) {
      if (typeof pair !== 'object' || pair === null || !isIterable(pair)) {
        throw idlError('Headers constructor', `init[${index}] (${String(pair)}) is not iterable.`);
      }
      const items: unknown[] = [];
      for (const item of pair) ArrayPrototypePush(items, item);
      if (items.length !== 2) {
        throw idlError('Headers constructor', `expected name/value pair to be length 2, found ${items.length}.`);
      }
      appendHeader(list, guard, items[0], items[1]);
      index++;
    }
    return;
  }
  const keys = ReflectOwnKeys(init as object);
  for (let i = 0; i < keys.length; i++) {
    const key = keys[i];
    if (!ObjectGetOwnPropertyDescriptor(init as object, key)?.enumerable) continue;
    if (typeof key === 'symbol') {
      throw idlError('Headers constructor', `Key ${String(key)} in init is a symbol, which cannot be converted to a ByteString.`);
    }
    appendHeader(list, guard, key, (init as Record<string, unknown>)[key as string]);
  }
}

export class Headers {
  #list = new HeaderList();
  #guard: Guard = 'none';

  static {
    refuseClones((value) => #list in value);
    isHeaders = (value: unknown): value is Headers =>
      typeof value === 'object' && value !== null && #list in value;
    listOfHeaders = (headers) => headers.#list;
    adoptHeaders = (headers, list, guard) => {
      headers.#list = list;
      headers.#guard = guard;
    };
    guardOf = (headers) => headers.#guard;
    headerPairs = (headers) => {
      brand(isHeaders(headers));
      return headers.#list.sorted();
    };
  }

  constructor(init: HeadersInit | undefined = undefined) {
    if (init !== undefined) fillHeaders(this.#list, this.#guard, init);
  }

  append(name: string, value: string): void {
    brand(isHeaders(this));
    argumentCheck(arguments.length, 2, 'Headers.append');
    appendHeader(this.#list, this.#guard, name, value);
  }

  delete(name: string): void {
    brand(isHeaders(this));
    argumentCheck(arguments.length, 1, 'Headers.delete');
    const key = toByteString(name, 'Headers.delete', 'name');
    requireName(key, 'Headers.delete');
    if (this.#guard === 'immutable') throw new TypeError('immutable');
    this.#list.delete(key);
  }

  get(name: string): string | null {
    brand(isHeaders(this));
    argumentCheck(arguments.length, 1, 'Headers.get');
    const key = toByteString(name, 'Headers.get', 'name');
    requireName(key, 'Headers.get');
    return this.#list.get(key);
  }

  getSetCookie(): string[] {
    brand(isHeaders(this));
    return ArrayPrototypeSlice(this.#list.cookies);
  }

  has(name: string): boolean {
    brand(isHeaders(this));
    argumentCheck(arguments.length, 1, 'Headers.has');
    const key = toByteString(name, 'Headers.has', 'name');
    requireName(key, 'Headers.has');
    return this.#list.has(key);
  }

  set(name: string, value: string): void {
    brand(isHeaders(this));
    argumentCheck(arguments.length, 2, 'Headers.set');
    const prefix = 'Headers.set';
    const key = toByteString(name, prefix, 'name');
    const text = normalizeHeaderValue(toByteString(value, prefix, 'value'));
    requireName(key, prefix);
    requireValue(text, prefix);
    if (this.#guard === 'immutable') throw new TypeError('immutable');
    this.#list.set(key, text);
  }

  [customInspectSymbol](depth: number, options: InspectOptions): string {
    options.depth ??= depth;
    return `Headers ${formatWithOptions(options, this.#list.written())}`;
  }
}

// ---------------------------------------------------------------------------
// FormData
// ---------------------------------------------------------------------------

type FormValue = string | File;
type FormEntry = [string, FormValue];

let formEntries: (form: FormData) => FormEntry[];
let formBoundary: (form: FormData) => string;

// A Blob in a form is a File: its own name if it has one, else "blob".
function formValue(value: unknown, filename: unknown, prefix: string): FormValue {
  if (!isBlob(value)) {
    if (filename !== undefined || prefix === '') throw idlError(prefix, `Expected value ("${JSONStringify(value)}") to be an instance of Blob.`);
    return toUSVString(value);
  }
  let file: File = value instanceof File ? value : new File([value], 'blob', { type: value.type });
  if (filename !== undefined) {
    file = new File([file], toUSVString(filename), { type: file.type, lastModified: file.lastModified });
  }
  return file;
}

export class FormData {
  #entries: FormEntry[] = [];
  #boundary: string | undefined = undefined;

  static {
    refuseClones((value) => #entries in value);
    formEntries = (form) => {
      brand(#entries in form);
      return form.#entries;
    };
    formBoundary = (form) => form.#boundary ??=
      `----formdata-undici-0${StringPrototypePadStart(String(MathFloor(MathRandom() * 1e11)), 11, '0')}`;
  }

  constructor(form: undefined = undefined) {
    if (form !== undefined) {
      throw idlError('FormData constructor', 'Argument 1 could not be converted to: undefined.');
    }
  }

  append(name: string, value: unknown, ...rest: unknown[]): void {
    brand(#entries in this);
    argumentCheck(arguments.length, 2, 'FormData.append');
    const key = toUSVString(name);
    if (arguments.length >= 3 && !isBlob(value)) {
      throw idlError('FormData.append', `Expected value ("${JSONStringify(value)}") to be an instance of Blob.`);
    }
    ArrayPrototypePush(this.#entries, [key, formValue(value, rest[0], 'FormData.append')]);
  }

  delete(name: string): void {
    brand(#entries in this);
    argumentCheck(arguments.length, 1, 'FormData.delete');
    const key = toUSVString(name);
    const kept: FormEntry[] = [];
    for (let i = 0; i < this.#entries.length; i++) {
      if (this.#entries[i][0] !== key) ArrayPrototypePush(kept, this.#entries[i]);
    }
    this.#entries = kept;
  }

  get(name: string): FormValue | null {
    brand(#entries in this);
    argumentCheck(arguments.length, 1, 'FormData.get');
    const key = toUSVString(name);
    for (let i = 0; i < this.#entries.length; i++) {
      if (this.#entries[i][0] === key) return this.#entries[i][1];
    }
    return null;
  }

  getAll(name: string): FormValue[] {
    brand(#entries in this);
    argumentCheck(arguments.length, 1, 'FormData.getAll');
    const key = toUSVString(name);
    const out: FormValue[] = [];
    for (let i = 0; i < this.#entries.length; i++) {
      if (this.#entries[i][0] === key) ArrayPrototypePush(out, this.#entries[i][1]);
    }
    return out;
  }

  has(name: string): boolean {
    brand(#entries in this);
    argumentCheck(arguments.length, 1, 'FormData.has');
    const key = toUSVString(name);
    for (let i = 0; i < this.#entries.length; i++) {
      if (this.#entries[i][0] === key) return true;
    }
    return false;
  }

  set(name: string, value: unknown, ...rest: unknown[]): void {
    brand(#entries in this);
    argumentCheck(arguments.length, 2, 'FormData.set');
    const key = toUSVString(name);
    if (arguments.length >= 3 && !isBlob(value)) {
      throw idlError('FormData.set', `Expected value ("${JSONStringify(value)}") to be an instance of Blob.`);
    }
    const entry: FormEntry = [key, formValue(value, rest[0], 'FormData.set')];
    const next: FormEntry[] = [];
    let placed = false;
    for (let i = 0; i < this.#entries.length; i++) {
      if (this.#entries[i][0] !== key) {
        ArrayPrototypePush(next, this.#entries[i]);
      } else if (!placed) {
        ArrayPrototypePush(next, entry);
        placed = true;
      }
    }
    if (!placed) ArrayPrototypePush(next, entry);
    this.#entries = next;
  }

  [customInspectSymbol](depth: number, options: InspectOptions): string {
    const shown = ObjectCreate(null) as Record<string, FormValue | FormValue[]>;
    for (let i = 0; i < this.#entries.length; i++) {
      const { 0: name, 1: value } = this.#entries[i];
      const before = shown[name];
      if (before === undefined) shown[name] = value;
      else if (ArrayIsArray(before)) ArrayPrototypePush(before, value);
      else shown[name] = [before as FormValue, value];
    }
    options.depth ??= depth;
    const output = formatWithOptions(options, shown);
    return `FormData ${StringPrototypeSlice(output, StringPrototypeIndexOf(output, ']') + 2)}`;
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
    argumentCheck(arguments.length, 1, `${name}.forEach`);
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

// ---------------------------------------------------------------------------
// Bodies
// ---------------------------------------------------------------------------

const kDisturbed: unique symbol = SymbolFor('nodejs.stream.disturbed') as typeof kDisturbed;

function isDisturbed(stream: ReadableStream): boolean {
  return (stream as object as { [kDisturbed]: boolean })[kDisturbed];
}

interface StreamController {
  enqueue(chunk: Uint8Array): void;
  close(): void;
  error(reason: unknown): void;
  readonly desiredSize: number | null;
}

/**
 * A request's or response's body: bytes that are at hand, or a stream. Bytes are
 * made a stream only when a program asks for `body`.
 */
class Body {
  source: Uint8Array | null;
  #stream: ReadableStream | null;
  // The bytes were taken without a stream.
  #used = false;

  constructor(source: Uint8Array | null, stream: ReadableStream | null = null) {
    this.source = source;
    this.#stream = stream;
  }

  get stream(): ReadableStream {
    if (this.#stream === null) {
      const bytes = this.source!;
      this.#stream = new ReadableStream({
        type: 'bytes',
        start(controller: StreamController) {
          if (bytes.byteLength > 0) controller.enqueue(new Uint8Array(bytes));
          controller.close();
        },
      });
      // Read already: the stream shows that, locked to the reader that did.
      if (this.#used) this.#stream.getReader().cancel();
    }
    return this.#stream;
  }

  get disturbed(): boolean {
    return this.#stream === null ? this.#used : isDisturbed(this.#stream);
  }

  get unusable(): boolean {
    return this.#stream === null ? this.#used : this.#stream.locked || isDisturbed(this.#stream);
  }

  read(): Promise<Uint8Array> {
    if (this.#stream === null) {
      this.#used = true;
      return PromiseResolve(new Uint8Array(this.source!));
    }
    return readAll(this.#stream);
  }

  // What `clone` gives: the same bytes, or a branch of the stream.
  branch(): Body {
    if (this.#stream === null) return new Body(this.source);
    const { 0: kept, 1: given } = this.#stream.tee();
    this.#stream = kept;
    return new Body(this.source, given);
  }

  // A `Request` made from another takes its body, which the other has then used.
  take(): Body {
    if (this.#stream === null) {
      this.#used = true;
      return new Body(this.source);
    }
    return new Body(this.source, this.#stream.pipeThrough(new TransformStream()) as ReadableStream);
  }
}

async function readAll(stream: ReadableStream): Promise<Uint8Array> {
  const reader = stream.getReader() as ReadableStreamDefaultReader;
  const chunks: Uint8Array[] = [];
  let total = 0;
  while (true) {
    const { done, value } = await reader.read();
    if (done) break;
    if (!(value instanceof Uint8Array)) throw new TypeError('Received non-Uint8Array chunk');
    ArrayPrototypePush(chunks, value);
    total += value.byteLength;
  }
  const out = new Uint8Array(total);
  let offset = 0;
  for (let i = 0; i < chunks.length; i++) {
    out.set(chunks[i], offset);
    offset += chunks[i].byteLength;
  }
  return out;
}

function encodeUtf8(text: string): Uint8Array {
  return new TextEncoder().encode(text);
}

function escapeFormName(text: string): string {
  return StringPrototypeReplace(StringPrototypeReplace(StringPrototypeReplace(text, /\n/g, '%0A'), /\r/g, '%0D'), /"/g, '%22');
}

function crlf(text: string): string {
  return StringPrototypeReplace(text, /\r?\n|\r/g, '\r\n');
}

function encodeForm(form: FormData, boundary: string): Uint8Array {
  const parts: Uint8Array[] = [];
  const entries = formEntries(form);
  for (let i = 0; i < entries.length; i++) {
    const { 0: name, 1: value } = entries[i];
    const head = `--${boundary}\r\nContent-Disposition: form-data; name="${escapeFormName(crlf(name))}"`;
    if (typeof value === 'string') {
      ArrayPrototypePush(parts, encodeUtf8(`${head}\r\n\r\n${crlf(value)}\r\n`));
    } else {
      const filename = value.name ? `; filename="${escapeFormName(value.name)}"` : '';
      ArrayPrototypePush(parts,
        encodeUtf8(`${head}${filename}\r\nContent-Type: ${value.type || 'application/octet-stream'}\r\n\r\n`),
        blobBytes(value), encodeUtf8('\r\n'));
    }
  }
  ArrayPrototypePush(parts, encodeUtf8(`--${boundary}--\r\n`));
  return Buffer.concat(parts);
}

interface Extracted {
  body: Body;
  type: string | null;
}

// Fetch's "extract a body": the bytes or stream, and the Content-Type it implies.
function extractBody(value: unknown, keepalive: boolean): Extracted {
  if (value instanceof ReadableStream) {
    if (keepalive) throw new TypeError('keepalive');
    const stream = value as ReadableStream;
    if (stream.locked || isDisturbed(stream)) {
      throw new TypeError('Response body object should not be disturbed or locked');
    }
    return { body: new Body(null, stream), type: null };
  }
  if (isBlob(value)) {
    return { body: new Body(new Uint8Array(blobBytes(value))), type: value.type || null };
  }
  if (ArrayBufferIsView(value)) {
    return { body: new Body(new Uint8Array(value.buffer.slice(value.byteOffset, value.byteOffset + value.byteLength))), type: null };
  }
  if (isAnyArrayBuffer(value)) {
    return { body: new Body(new Uint8Array((value as ArrayBuffer).slice(0))), type: null };
  }
  if (value instanceof FormData) {
    const boundary = formBoundary(value);
    return { body: new Body(encodeForm(value, boundary)), type: `multipart/form-data; boundary=${boundary}` };
  }
  if (value instanceof URLSearchParams) {
    return { body: new Body(encodeUtf8(String(value))), type: 'application/x-www-form-urlencoded;charset=UTF-8' };
  }
  if (typeof value === 'object' && value !== null && SymbolAsyncIterator in value) {
    if (keepalive) throw new TypeError('keepalive');
    const chunks = ReadableStream.from(value as AsyncIterable<unknown>);
    const stream = chunks.pipeThrough(new TransformStream({
      transform(chunk: unknown, controller: { enqueue(bytes: Uint8Array): void }) {
        const bytes = chunk instanceof Uint8Array ? chunk : Buffer.from(chunk as string);
        if (bytes.byteLength) controller.enqueue(bytes);
      },
    })) as ReadableStream;
    return { body: new Body(null, stream), type: null };
  }
  return { body: new Body(encodeUtf8(toUSVString(value))), type: 'text/plain;charset=UTF-8' };
}

// The MIME type the Content-Type names: the last one of its list that parses.
function mimeType(headers: Headers): MIMEType | null {
  const header = listOfHeaders(headers).get('content-type');
  if (header === null) return null;
  const values: string[] = [];
  let start = 0;
  let quoted = false;
  for (let i = 0; i <= header.length; i++) {
    const c = header[i];
    if (c === '"') quoted = !quoted;
    else if (quoted && c === '\\') i++;
    if (i >= header.length || (c === ',' && !quoted)) {
      ArrayPrototypePush(values, StringPrototypeSlice(header, start, i));
      start = i + 1;
    }
  }
  let result: MIMEType | null = null;
  let essence = '';
  let charset: string | null = null;
  for (let i = 0; i < values.length; i++) {
    let parsed: MIMEType;
    try {
      parsed = new MIMEType(values[i]);
    } catch {
      continue;
    }
    if (parsed.essence === '*/*') continue;
    result = parsed;
    if (parsed.essence !== essence) {
      charset = parsed.params.get('charset');
      essence = parsed.essence;
    } else if (!parsed.params.has('charset') && charset !== null) {
      parsed.params.set('charset', charset);
    }
  }
  return result;
}

function formDataError(cause: string): TypeError {
  return new TypeError('Failed to parse body as FormData.', { cause: new TypeError(cause) });
}

// undici's multipart/form-data parser. The bytes are searched as a latin1 string,
// one unit for each.
function parseMultipart(bytes: Uint8Array, type: MIMEType): FormData {
  const given = type.params.get('boundary');
  if (given === null) throw formDataError('missing boundary in content-type header');
  const input = Buffer.from(bytes.buffer, bytes.byteOffset, bytes.byteLength).toString('latin1');
  const utf8 = (text: string): string => Buffer.from(text, 'latin1').toString('utf8');
  const boundary = `--${given}`;
  const form = new FormData();
  let at = input.indexOf(boundary);
  if (at === -1) throw formDataError('no boundary found in multipart body');
  while (true) {
    if (!input.startsWith(boundary, at)) throw formDataError('expected a value starting with -- and the boundary');
    at += boundary.length;
    if (input.startsWith('--', at)) return form;
    if (!input.startsWith('\r\n', at)) throw formDataError('expected CRLF');
    at += 2;
    let name: string | null = null;
    let filename: string | null = null;
    let contentType: string | null = null;
    let base64 = false;
    while (!input.startsWith('\r\n', at)) {
      const end = input.indexOf('\r\n', at);
      if (end === -1) throw formDataError('expected CRLF');
      const line = input.slice(at, end);
      at = end + 2;
      const colon = line.indexOf(':');
      if (colon === -1) throw formDataError('expected :');
      const header = line.slice(0, colon).trim().toLowerCase();
      const rest = line.slice(colon + 1).trim();
      if (!isToken(header)) throw formDataError('header name does not match the field-name token production');
      if (header === 'content-type') {
        contentType = rest;
      } else if (header === 'content-transfer-encoding') {
        base64 = rest === 'base64';
      } else if (header === 'content-disposition') {
        if (RegExpPrototypeExec(/^form-data\b/i, rest) === null) throw formDataError('expected form-data for content-disposition header');
        const attribute = /;[ \t]*([^=;*\s]+)(\*)?=[ \t]*(?:"([^"\r\n]*)"|([^;\s]*))/g;
        let extended = false;
        let match: RegExpExecArray | null;
        while ((match = attribute.exec(rest)) !== null) {
          const key = match[1].toLowerCase();
          let text: string;
          if (match[2] === '*') {
            const value = /^utf-8'[^']*'(.*)$/i.exec(match[4] ?? '');
            if (value === null) throw formDataError('unknown charset, expected utf-8');
            text = decodeURIComponent(value[1]);
          } else if (match[3] !== undefined) {
            text = utf8(match[3]).replace(/%0A/ig, '\n').replace(/%0D/ig, '\r').replace(/%22/g, '"');
          } else {
            text = utf8(match[4]);
          }
          if (key === 'name') {
            name = text;
          } else if (key === 'filename') {
            if (match[2] === '*') {
              filename = text;
              extended = true;
            } else if (!extended) {
              filename = text;
            }
          }
        }
        if (name === null) throw formDataError('name attribute is required in content-disposition header');
      }
    }
    if (name === null) throw formDataError('header name is null');
    at += 2;
    const next = input.indexOf(given, at);
    if (next === -1) throw formDataError('expected boundary after body');
    let data = Buffer.from(input.slice(at, next - 4), 'latin1');
    at += data.length;
    if (base64) data = Buffer.from(data.toString(), 'base64');
    if (!input.startsWith('\r\n', at)) throw formDataError('expected CRLF');
    at += 2;
    if (filename === null) {
      formEntries(form).push([name, data.toString('utf8')]);
    } else {
      contentType ??= 'text/plain';
      if (RegExpPrototypeExec(/[^\x00-\x7f]/, contentType) !== null) contentType = '';
      formEntries(form).push([name, new File([data], filename, { type: contentType })]);
    }
  }
}

function parseForm(bytes: Uint8Array, type: MIMEType | null): FormData {
  if (type?.essence === 'multipart/form-data') return parseMultipart(bytes, type);
  if (type?.essence === 'application/x-www-form-urlencoded') {
    const form = new FormData();
    const text = Buffer.from(bytes.buffer, bytes.byteOffset, bytes.byteLength).toString('utf8');
    for (const { 0: name, 1: value } of new URLSearchParams(text)) form.append(name, value);
    return form;
  }
  throw new TypeError('Content-Type was not one of "multipart/form-data" or "application/x-www-form-urlencoded".');
}

/** What `Request` and `Response` keep for the body's members. */
interface BodyOwner {
  body: Body | null;
  headers: Headers;
}

// The bytes, which uses the body up. A null body is empty and stays unused.
function consume(owner: BodyOwner): Promise<Uint8Array> {
  const { body } = owner;
  if (body === null) return PromiseResolve(new Uint8Array(0));
  if (body.unusable) return PromiseReject(new TypeError('Body is unusable: Body has already been read'));
  return body.read();
}

// The text, without a byte order mark.
function decodeText(bytes: Uint8Array): string {
  return new TextDecoder().decode(bytes);
}

function inspectAs(name: string, shown: object, depth: number, options: InspectOptions): string {
  if (depth < 0) return `[${name}]`;
  const text = inspect(shown, { ...options, depth: options.depth == null ? null : options.depth - 1 });
  return `${name} ${StringPrototypeReplace(text, '[Object: null prototype] ', '')}`;
}

// ---------------------------------------------------------------------------
// Request
// ---------------------------------------------------------------------------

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
  window?: unknown;
  priority?: string;
}

const referrerPolicies = [
  '', 'no-referrer', 'no-referrer-when-downgrade', 'same-origin', 'origin', 'strict-origin',
  'origin-when-cross-origin', 'strict-origin-when-cross-origin', 'unsafe-url',
];
const normalizedMethods = new SafeSet<string>(['DELETE', 'GET', 'HEAD', 'OPTIONS', 'POST', 'PUT']);

function normalizeMethod(method: string): string {
  const upper = StringPrototypeToUpperCase(method);
  if (normalizedMethods.has(upper)) return upper;
  if (!isToken(method)) throw new TypeError(`'${method}' is not a valid HTTP method.`);
  if (upper === 'CONNECT' || upper === 'TRACE' || upper === 'TRACK') {
    throw new TypeError(`'${method}' HTTP method is unsupported.`);
  }
  return method;
}

interface RequestMembers {
  method: string | undefined;
  headers: unknown;
  body: unknown;
  referrer: string | undefined;
  referrerPolicy: string | undefined;
  mode: string | undefined;
  credentials: string | undefined;
  cache: string | undefined;
  redirect: string | undefined;
  integrity: string | undefined;
  keepalive: boolean | undefined;
  signal: AbortSignal | null | undefined;
  window: unknown;
  duplex: string | undefined;
  hasKey: boolean;
}

// Web IDL's conversion of `RequestInit`, member by member.
function requestMembers(init: unknown): RequestMembers {
  const dict = toDictionary(init);
  const read = <T>(key: string, convert: (value: unknown) => T): T | undefined => {
    const value = dict[key];
    return value === undefined ? undefined : convert(value);
  };
  const members: RequestMembers = {
    method: read('method', (v) => toByteString(v, 'RequestInit', 'method')),
    headers: dict.headers,
    body: dict.body,
    referrer: read('referrer', toUSVString),
    referrerPolicy: read('referrerPolicy', (v) => toEnum(v, referrerPolicies)),
    mode: read('mode', (v) => toEnum(v, ['navigate', 'same-origin', 'no-cors', 'cors'])),
    credentials: read('credentials', (v) => toEnum(v, ['omit', 'same-origin', 'include'])),
    cache: read('cache', (v) => toEnum(v, ['default', 'no-store', 'reload', 'no-cache', 'force-cache', 'only-if-cached'])),
    redirect: read('redirect', (v) => toEnum(v, ['follow', 'manual', 'error'])),
    integrity: read('integrity', String),
    keepalive: read('keepalive', (v) => !!v),
    signal: read('signal', (v) => {
      if (v !== null && !(v instanceof AbortSignal)) {
        throw idlError('RequestInit', `Expected signal ("${String(v)}") to be an instance of AbortSignal.`);
      }
      return v as AbortSignal | null;
    }),
    window: dict.window,
    duplex: read('duplex', (v) => toEnum(v, ['half'])),
    hasKey: ObjectKeys(dict).length !== 0,
  };
  read('priority', (v) => toEnum(v, ['high', 'low', 'auto']));
  return members;
}

function parseURL(input: string): URL {
  try {
    return new URL(input);
  } catch (error) {
    throw new TypeError(`Failed to parse URL from ${input}`, { cause: error });
  }
}

// A signal of its own that aborts with `signal`.
function followingSignal(signal: AbortSignal | null | undefined): AbortSignal {
  const controller = new AbortController();
  if (signal) {
    if (signal.aborted) controller.abort(signal.reason);
    else signal.addEventListener('abort', () => controller.abort(signal.reason), { once: true });
  }
  return controller.signal;
}

let requestOwner: (value: unknown) => BodyOwner;

export class Request {
  #own: BodyOwner = { body: null, headers: new Headers() };
  #url: string;
  #method = 'GET';
  #signal: AbortSignal;
  #cache = 'default';
  #credentials = 'same-origin';
  #destination = '';
  #integrity = '';
  #keepalive = false;
  #mode = 'cors';
  #redirect = 'follow';
  #referrer = 'about:client';
  #referrerPolicy = '';

  static {
    refuseClones((value) => #own in value);
    requestOwner = (value) => {
      brand(typeof value === 'object' && value !== null && #own in value);
      return (value as Request).#own;
    };
  }

  constructor(input: string | URL | Request, init: RequestInit | undefined = undefined) {
    argumentCheck(arguments.length, 1, 'Request constructor');
    const from = typeof input === 'object' && input !== null && #own in input ? input as Request : null;
    const text = from === null ? toUSVString(input) : '';
    const members = requestMembers(init);

    let signal: AbortSignal | null | undefined;
    if (from === null) {
      const url = parseURL(text);
      if (url.username || url.password) {
        throw new TypeError(`Request cannot be constructed from a URL that includes credentials: ${text}`);
      }
      this.#url = url.href;
    } else {
      this.#url = from.#url;
      this.#method = from.#method;
      this.#cache = from.#cache;
      this.#credentials = from.#credentials;
      this.#destination = from.#destination;
      this.#integrity = from.#integrity;
      this.#keepalive = from.#keepalive;
      this.#mode = from.#mode;
      this.#redirect = from.#redirect;
      this.#referrer = from.#referrer;
      this.#referrerPolicy = from.#referrerPolicy;
      signal = from.#signal;
    }

    if (members.window !== undefined && members.window !== null) {
      throw new TypeError("'window' option 'client' must be null");
    }
    if (members.hasKey) {
      if (this.#mode === 'navigate') this.#mode = 'same-origin';
      this.#referrer = 'about:client';
      this.#referrerPolicy = '';
    }
    const { referrer } = members;
    if (referrer !== undefined) {
      if (referrer === '') {
        this.#referrer = '';
      } else {
        try {
          this.#referrer = new URL(referrer).href;
        } catch (error) {
          throw new TypeError(`Referrer "${referrer}" is not a valid URL.`, { cause: error });
        }
      }
    }
    if (members.referrerPolicy !== undefined) this.#referrerPolicy = members.referrerPolicy;
    if (members.mode === 'navigate') throw idlError('Request constructor', 'invalid request mode navigate.');
    if (members.mode !== undefined) this.#mode = members.mode;
    if (members.credentials !== undefined) this.#credentials = members.credentials;
    if (members.cache !== undefined) this.#cache = members.cache;
    if (this.#cache === 'only-if-cached' && this.#mode !== 'same-origin') {
      throw new TypeError("'only-if-cached' can be set only with 'same-origin' mode");
    }
    if (members.redirect !== undefined) this.#redirect = members.redirect;
    if (members.integrity !== undefined) this.#integrity = members.integrity;
    if (members.keepalive !== undefined) this.#keepalive = members.keepalive;
    if (members.method !== undefined) this.#method = normalizeMethod(members.method);
    if (members.signal !== undefined) signal = members.signal;
    this.#signal = followingSignal(signal);

    if (this.#mode === 'no-cors' && this.#method !== 'GET' && this.#method !== 'HEAD' && this.#method !== 'POST') {
      throw new TypeError(`'${this.#method} is unsupported in no-cors mode.`);
    }
    const headers = listOfHeaders(this.#own.headers);
    if (members.headers !== undefined) {
      fillHeaders(headers, 'none', members.headers);
    } else if (from !== null) {
      adoptHeaders(this.#own.headers, listOfHeaders(from.#own.headers).copy(), 'none');
    }

    const inherited = from === null ? null : from.#own.body;
    const given = members.body === undefined ? null : members.body;
    if ((given !== null || inherited !== null) && (this.#method === 'GET' || this.#method === 'HEAD')) {
      throw new TypeError('Request with GET/HEAD method cannot have body.');
    }
    let body: Body | null = null;
    if (given !== null) {
      const extracted = extractBody(given, this.#keepalive);
      body = extracted.body;
      const list = listOfHeaders(this.#own.headers);
      if (extracted.type !== null && !list.has('content-type')) list.append('content-type', extracted.type);
    }
    const used = body ?? inherited;
    if (used !== null && used.source === null) {
      if (given !== null && members.duplex === undefined) {
        throw new TypeError('RequestInit: duplex option is required when sending a body.');
      }
      if (this.#mode !== 'same-origin' && this.#mode !== 'cors') {
        throw new TypeError('If request is made from ReadableStream, mode should be "same-origin" or "cors"');
      }
    }
    if (body === null && inherited !== null) {
      if (inherited.unusable) {
        throw new TypeError('Cannot construct a Request with a Request object that has already been used.');
      }
      body = inherited.take();
    }
    this.#own.body = body;
  }

  get url(): string { return this.#url; }
  get method(): string { return this.#method; }
  get headers(): Headers { return this.#own.headers; }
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
  get isReloadNavigation(): boolean { brand(#url in this); return false; }
  get isHistoryNavigation(): boolean { brand(#url in this); return false; }
  get duplex(): string { brand(#url in this); return 'half'; }

  clone(): Request {
    const own = requestOwner(this);
    if (own.body?.unusable) throw new TypeError('unusable');
    const copy = new Request(this.#url, { signal: this.#signal });
    copy.#method = this.#method;
    copy.#cache = this.#cache;
    copy.#credentials = this.#credentials;
    copy.#destination = this.#destination;
    copy.#integrity = this.#integrity;
    copy.#keepalive = this.#keepalive;
    copy.#mode = this.#mode;
    copy.#redirect = this.#redirect;
    copy.#referrer = this.#referrer;
    copy.#referrerPolicy = this.#referrerPolicy;
    adoptHeaders(copy.#own.headers, listOfHeaders(own.headers).copy(), 'none');
    copy.#own.body = own.body?.branch() ?? null;
    return copy;
  }

  [customInspectSymbol](depth: number, options: InspectOptions): string {
    return inspectAs('Request', {
      method: this.#method,
      url: this.#url,
      headers: this.#own.headers,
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

// ---------------------------------------------------------------------------
// Response
// ---------------------------------------------------------------------------

export interface ResponseInit {
  status?: number;
  statusText?: string;
  headers?: HeadersInit;
}

interface ResponseMembers {
  headers: unknown;
  status: number;
  statusText: string;
}

function toUnsignedShort(value: unknown): number {
  const n = Number(value);
  if (NumberIsNaN(n) || n === Infinity || n === -Infinity) return 0;
  const whole = n < 0 ? -MathFloor(-n) : MathFloor(n);
  return ((whole % 65536) + 65536) % 65536;
}

function responseMembers(init: unknown): ResponseMembers {
  const dict = toDictionary(init);
  const { headers, status, statusText } = dict;
  return {
    headers,
    status: status === undefined ? 200 : toUnsignedShort(status),
    statusText: statusText === undefined ? '' : toByteString(statusText, 'ResponseInit', 'statusText'),
  };
}

function isNullBodyStatus(status: number): boolean {
  return status === 101 || status === 103 || status === 204 || status === 205 || status === 304;
}

interface ResponseState {
  status: number;
  statusText: string;
  url: string;
  redirected: boolean;
  type: string;
}

let responseOwner: (value: unknown) => BodyOwner;
let stateOf: (response: Response) => ResponseState;

export class Response {
  #own: BodyOwner = { body: null, headers: new Headers() };
  #state: ResponseState = { status: 200, statusText: '', url: '', redirected: false, type: 'default' };

  static {
    refuseClones((value) => #own in value);
    responseOwner = (value) => {
      brand(typeof value === 'object' && value !== null && #own in value);
      return (value as Response).#own;
    };
    stateOf = (response) => response.#state;
  }

  constructor(body: unknown = null, init: ResponseInit | undefined = undefined) {
    const extracted = body === null || body === undefined ? null : extractBody(body, false);
    initializeResponse(this, responseMembers(init), extracted);
  }

  get status(): number { return this.#state.status; }
  get statusText(): string { return this.#state.statusText; }
  get ok(): boolean { return this.#state.status >= 200 && this.#state.status < 300; }
  get headers(): Headers { return this.#own.headers; }
  get url(): string { return this.#state.url; }
  get redirected(): boolean { return this.#state.redirected; }
  get type(): string { return this.#state.type; }

  clone(): Response {
    const own = responseOwner(this);
    if (own.body?.unusable) throw new TypeError('Response.clone: Body has already been consumed.');
    const copy = new Response();
    ObjectAssign(copy.#state, this.#state);
    adoptHeaders(copy.#own.headers, listOfHeaders(own.headers).copy(), guardOf(own.headers));
    copy.#own.body = own.body?.branch() ?? null;
    return copy;
  }

  static error(): Response {
    const response = new Response();
    ObjectAssign(response.#state, { status: 0, type: 'error' });
    adoptHeaders(response.#own.headers, new HeaderList(), 'immutable');
    return response;
  }

  static redirect(url: string | URL, status = 302): Response {
    argumentCheck(arguments.length, 1, 'Response.redirect');
    const target = parseURL(toUSVString(url));
    const code = toUnsignedShort(status);
    if (code !== 301 && code !== 302 && code !== 303 && code !== 307 && code !== 308) {
      throw new RangeError(`Invalid status code ${code}`);
    }
    const response = new Response();
    response.#state.status = code;
    const list = new HeaderList();
    list.append('location', target.href);
    adoptHeaders(response.#own.headers, list, 'immutable');
    return response;
  }

  static json(data: unknown, init: ResponseInit | undefined = undefined): Response {
    argumentCheck(arguments.length, 1, 'Response.json');
    const members = responseMembers(init);
    const text = JSONStringify(data) as string | undefined;
    if (text === undefined) throw new TypeError('Value is not JSON serializable');
    const response = new Response();
    initializeResponse(response, members, { body: new Body(encodeUtf8(text)), type: 'application/json' });
    return response;
  }

  [customInspectSymbol](depth: number, options: InspectOptions): string {
    const { body, headers } = this.#own;
    return inspectAs('Response', {
      status: this.#state.status,
      statusText: this.#state.statusText,
      headers,
      body: body === null ? null : body.stream,
      bodyUsed: body !== null && body.disturbed,
      ok: this.ok,
      redirected: this.#state.redirected,
      type: this.#state.type,
      url: this.#state.url,
    }, depth, options);
  }
}

function initializeResponse(response: Response, init: ResponseMembers, extracted: Extracted | null): void {
  const { status, statusText } = init;
  if (status < 200 || status > 599) {
    throw new RangeError('init["status"] must be in the range of 200 to 599, inclusive.');
  }
  for (let i = 0; i < statusText.length; i++) {
    const unit = StringPrototypeCharCodeAt(statusText, i);
    if (!(unit === 9 || (unit >= 32 && unit !== 127))) throw new TypeError('Invalid statusText');
  }
  const own = responseOwner(response);
  const state = stateOf(response);
  state.status = status;
  state.statusText = statusText;
  const list = listOfHeaders(own.headers);
  if (init.headers !== undefined) fillHeaders(list, 'none', init.headers);
  if (extracted !== null) {
    if (isNullBodyStatus(status)) throw idlError('Response constructor', `Invalid response status code ${status}`);
    own.body = extracted.body;
    if (extracted.type !== null && !list.has('content-type')) list.append('content-type', extracted.type);
  }
}

// A response as the network gave it, which no check of `new Response` limits.
function receivedResponse(
  url: string, status: number, statusText: string, headers: HeaderList,
  body: Uint8Array | ReadableStream | null,
): Response {
  const response = new Response();
  ObjectAssign(stateOf(response), { status, statusText, url, type: 'basic' });
  const own = responseOwner(response);
  adoptHeaders(own.headers, headers, 'immutable');
  if (body === null || isNullBodyStatus(status)) own.body = null;
  else if (body instanceof Uint8Array) own.body = new Body(body);
  else own.body = new Body(null, body);
  return response;
}

// What the class declarations get from `iteratorMixin` and `mixinBody`.
export interface Headers {
  [Symbol.iterator](): IterableIterator<[string, string]>;
}
export interface FormData {
  [Symbol.iterator](): IterableIterator<FormEntry>;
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
function mixinBody(target: { prototype: object }, ownerOf: (value: unknown) => BodyOwner): void {
  const read = async (value: unknown): Promise<Uint8Array> => consume(ownerOf(value));
  const mixin: BodyMixin = {
    get body(): ReadableStream | null {
      return ownerOf(this).body?.stream ?? null;
    },
    get bodyUsed(): boolean {
      return ownerOf(this).body?.disturbed ?? false;
    },
    async blob(): Promise<Blob> {
      const bytes = await read(this);
      const type = mimeType(ownerOf(this).headers);
      return new Blob([bytes], { type: type === null ? '' : String(type) });
    },
    async arrayBuffer(): Promise<ArrayBuffer> {
      return (await read(this)).buffer as ArrayBuffer;
    },
    async text(): Promise<string> {
      return decodeText(await read(this));
    },
    async json(): Promise<unknown> {
      return JSONParse(decodeText(await read(this)));
    },
    async formData(): Promise<FormData> {
      const bytes = await read(this);
      return parseForm(bytes, mimeType(ownerOf(this).headers));
    },
    bytes(): Promise<Uint8Array> {
      return read(this);
    },
    textStream(): ReadableStream {
      const owner = ownerOf(this);
      if (owner.body?.unusable) throw new TypeError('Body is unusable: Body has already been read');
      const stream = owner.body?.stream ?? new ReadableStream({ start(controller: StreamController) { controller.close(); } });
      const { TextDecoderStream } = require('node:internal/webstreams/encoding') as { TextDecoderStream: new () => Parameters<ReadableStream['pipeThrough']>[0] };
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
  if (req.signal.aborted) throw req.signal.reason;
  const parsed = new URL(req.url);
  if (parsed.protocol === 'blob:') {
    const blob = resolveObjectURL(req.url);
    if (blob === undefined) {
      throw new TypeError('fetch failed', { cause: new Error('invalid blob URL') });
    }
    const bytes = new Uint8Array(await blob.arrayBuffer());
    if (req.signal.aborted) throw req.signal.reason;
    const headers = new HeaderList();
    headers.append('content-length', String(bytes.byteLength));
    headers.append('content-type', blob.type);
    return receivedResponse(req.url, 200, 'OK', headers, bytes);
  }
  return httpFetch(req, parsed);
}

interface RoundTrip {
  status: number;
  statusText: string;
  headers: HeaderList;
  body: ReadableStream | null;
  discard(): void;
}

interface Incoming {
  statusCode?: number;
  statusMessage?: string;
  headers: Record<string, string | string[] | undefined>;
  socket?: { destroy(): void };
  on(event: 'data', listener: (chunk: Buffer | string) => void): void;
  on(event: 'end', listener: () => void): void;
  on(event: 'error', listener: (err: Error) => void): void;
  pause(): void;
  resume(): void;
  destroy(): void;
}

interface ClientReq {
  on(event: 'error', listener: (err: Error) => void): void;
  write(chunk: Buffer): void;
  end(): void;
  destroy(): void;
  socket?: { destroy(): void } | null;
}

interface ByteTransform {
  write(chunk: Uint8Array): boolean;
  end(): void;
  destroy(): void;
  on(event: 'data', listener: (chunk: Buffer) => void): void;
  on(event: 'end', listener: () => void): void;
  on(event: 'error', listener: (err: Error) => void): void;
}

function networkError(cause: unknown): TypeError {
  return new TypeError('fetch failed', { cause: typeof cause === 'string' ? new Error(cause) : cause });
}

// What reading a body fails with when its connection is lost, as undici words it.
function terminated(error: Error & { code?: string }): TypeError {
  let cause: Error = error;
  if (error.code === 'ECONNRESET') {
    const closed = new Error('other side closed') as Error & { code: string };
    closed.name = 'SocketError';
    closed.code = 'UND_ERR_SOCKET';
    cause = closed;
  }
  return new TypeError('terminated', { cause });
}

function headerListOf(raw: Record<string, string | string[] | undefined>): HeaderList {
  const list = new HeaderList();
  const keys = ObjectKeys(raw);
  for (let i = 0; i < keys.length; i++) {
    const k = keys[i];
    const v = raw[k];
    if (ArrayIsArray(v)) {
      for (let j = 0; j < v.length; j++) list.append(k, v[j]);
    } else if (v !== undefined) {
      list.append(k, v);
    }
  }
  return list;
}

function destroyExchange(clientReq: ClientReq, res: Incoming | null): void {
  clientReq.destroy();
  clientReq.socket?.destroy();
  res?.destroy();
  res?.socket?.destroy();
}

// undici leaves the body encoded when any coding is one it does not know.
function contentCodings(headers: HeaderList): string[] | null {
  const value = headers.get('content-encoding');
  if (value === null || value === '') return [];
  const parts = StringPrototypeSplit(StringPrototypeToLowerCase(value), ',');
  if (parts.length > 5) {
    throw new Error(`too many content-encodings in response: ${parts.length}, maximum allowed is 5`);
  }
  const codings: string[] = [];
  for (let i = 0; i < parts.length; i++) {
    const coding = StringPrototypeTrim(parts[i]);
    if (coding !== 'gzip' && coding !== 'x-gzip' && coding !== 'deflate' && coding !== 'br' && coding !== 'zstd') {
      return null;
    }
    ArrayPrototypePush(codings, coding);
  }
  return codings;
}

// Loaded by the first encoded body: `fetch` loads with `structuredClone`.
function zlibModule(): typeof import('node:zlib') {
  return require('node:zlib') as typeof import('node:zlib');
}

function decoderFor(coding: string): ByteTransform {
  const { createBrotliDecompress, createGunzip, createZstdDecompress, constants: zlibConstants } = zlibModule();
  const zlibFlush = { flush: zlibConstants.Z_SYNC_FLUSH, finishFlush: zlibConstants.Z_SYNC_FLUSH };
  if (coding === 'gzip' || coding === 'x-gzip') return createGunzip(zlibFlush) as ByteTransform;
  if (coding === 'br') {
    return createBrotliDecompress({
      flush: zlibConstants.BROTLI_OPERATION_FLUSH,
      finishFlush: zlibConstants.BROTLI_OPERATION_FLUSH,
    }) as ByteTransform;
  }
  return createZstdDecompress({
    flush: zlibConstants.ZSTD_e_continue,
    finishFlush: zlibConstants.ZSTD_e_end,
  }) as ByteTransform;
}

// A deflate body is zlib-wrapped when the low nibble of its first byte is 8.
function inflateChoice(): ByteTransform & { push(chunk: Uint8Array, done: boolean): void } {
  const { createInflate, createInflateRaw, constants: zlibConstants } = zlibModule();
  const zlibFlush = { flush: zlibConstants.Z_SYNC_FLUSH, finishFlush: zlibConstants.Z_SYNC_FLUSH };
  let inner: ByteTransform | null = null;
  const pending: Uint8Array[] = [];
  let ended = false;
  const listeners: {
    data: Array<(chunk: Buffer) => void>;
    end: Array<() => void>;
    error: Array<(err: Error) => void>;
  } = { data: [], end: [], error: [] };
  const emit = (kind: 'data' | 'end' | 'error', arg?: Buffer | Error): void => {
    if (kind === 'data') {
      for (let i = 0; i < listeners.data.length; i++) listeners.data[i](arg as Buffer);
    } else if (kind === 'end') {
      for (let i = 0; i < listeners.end.length; i++) listeners.end[i]();
    } else {
      for (let i = 0; i < listeners.error.length; i++) listeners.error[i](arg as Error);
    }
  };
  const attach = (stream: ByteTransform): void => {
    inner = stream;
    stream.on('data', (chunk) => emit('data', chunk));
    stream.on('end', () => emit('end'));
    stream.on('error', (err) => emit('error', err));
    for (let i = 0; i < pending.length; i++) stream.write(pending[i]);
    pending.length = 0;
    if (ended) stream.end();
  };
  return {
    write(chunk: Uint8Array): boolean {
      this.push(chunk, false);
      return true;
    },
    end(): void {
      this.push(new Uint8Array(0), true);
    },
    destroy(): void {
      inner?.destroy();
    },
    on(event: 'data' | 'end' | 'error', listener: ((chunk: Buffer) => void) | (() => void) | ((err: Error) => void)): void {
      if (event === 'data') ArrayPrototypePush(listeners.data, listener as (chunk: Buffer) => void);
      else if (event === 'end') ArrayPrototypePush(listeners.end, listener as () => void);
      else ArrayPrototypePush(listeners.error, listener as (err: Error) => void);
    },
    push(chunk: Uint8Array, done: boolean): void {
      if (inner === null && chunk.byteLength > 0) {
        attach(((chunk[0] & 0x0f) === 0x08 ? createInflate(zlibFlush) : createInflateRaw(zlibFlush)) as ByteTransform);
      }
      if (inner === null) {
        if (chunk.byteLength > 0) ArrayPrototypePush(pending, chunk);
        if (done) {
          ended = true;
          emit('end');
        }
        return;
      }
      if (chunk.byteLength > 0) inner.write(chunk);
      if (done) inner.end();
    },
  };
}

// How much of a body waits, unread, before the socket stops being read.
const kBodyBuffered = 64 * 1024;

function responseBody(
  res: Incoming, codings: string[] | null, signal: AbortSignal, clientReq: ClientReq, timing: ResourceTiming,
): ReadableStream {
  let controller: StreamController | null = null;
  let failed = false;
  let failReason: unknown;
  const stages: ByteTransform[] = [];
  const stop = (): void => {
    signal.removeEventListener('abort', onAbort);
    for (let i = 0; i < stages.length; i++) stages[i].destroy();
    destroyExchange(clientReq, res);
  };
  const fail = (reason: unknown): void => {
    if (failed) return;
    failed = true;
    failReason = reason;
    if (!signal.aborted) timing.report();
    stop();
    controller?.error(reason);
  };
  const give = (chunk: Uint8Array): void => {
    if (controller === null) return;
    timing.info.decodedBodySize += chunk.byteLength;
    controller.enqueue(chunk);
    const room = controller.desiredSize;
    if (room !== null && room <= 0) res.pause();
  };
  // Set once every chunk is in the stream: the socket may then serve another request.
  let complete = false;
  // An abort still errors a body that has all arrived and has not been read.
  const onAbort = (): void => {
    if (complete) controller?.error(signal.reason);
    else fail(signal.reason);
  };
  if (signal.aborted) fail(signal.reason);
  else signal.addEventListener('abort', onAbort, { once: true });

  const finish = (): void => {
    if (failed) return;
    complete = true;
    timing.report();
    controller?.close();
  };

  let input: ((chunk: Uint8Array) => void) | null = null;
  let endInput: (() => void) | null = null;
  if (codings !== null && codings.length > 0) {
    for (let i = codings.length - 1; i >= 0; i--) {
      ArrayPrototypePush(stages, codings[i] === 'deflate' ? inflateChoice() : decoderFor(codings[i]));
    }
    for (let i = 0; i < stages.length; i++) {
      const stage = stages[i];
      const next = stages[i + 1];
      stage.on('data', (chunk) => {
        if (next) next.write(chunk);
        else if (!failed) give(new Uint8Array(chunk));
      });
      stage.on('error', (err) => fail(new TypeError('terminated', { cause: err })));
      if (!next) stage.on('end', finish);
      else stage.on('end', () => next.end());
    }
    input = (chunk) => stages[0].write(chunk);
    endInput = () => stages[0].end();
  }

  return new ReadableStream({
    start(streamController: StreamController) {
      controller = streamController;
      if (failed) {
        streamController.error(failReason);
        return;
      }
      res.on('data', (chunk) => {
        if (failed) return;
        const bytes = typeof chunk === 'string' ? Buffer.from(chunk) : chunk;
        timing.info.encodedBodySize += bytes.byteLength;
        if (input) input(bytes);
        else give(new Uint8Array(bytes));
      });
      res.on('end', () => {
        if (failed) return;
        if (endInput) endInput();
        else finish();
      });
      res.on('error', (err) => fail(signal.aborted ? signal.reason : terminated(err)));
    },
    // Asked for more: read on.
    pull() {
      res.resume();
    },
    cancel() {
      if (!failed) {
        failed = true;
        timing.report();
        stop();
      }
    },
  }, { highWaterMark: kBodyBuffered, size: (chunk: unknown): number => (chunk as Uint8Array).byteLength });
}

// One request. The promise settles when the headers arrive; the body is read after.
function roundTrip(
  url: URL, method: string, headers: Record<string, string>, body: Uint8Array | null,
  signal: AbortSignal, redirectMode: string, timing: ResourceTiming,
): Promise<RoundTrip> {
  // Loaded with the first request: `Headers` is used without one.
  const transport = url.protocol === 'https:' ?
    (require('node:https') as typeof import('node:https')) :
    (require('node:http') as typeof import('node:http'));
  return new Promise<RoundTrip>((resolve, reject) => {
    if (signal.aborted) {
      reject(signal.reason);
      return;
    }
    let settled = false;
    let res: Incoming | null = null;
    const clientReq = transport.request(url.href, { method, headers }, (incoming) => {
      res = incoming as Incoming;
      if (signal.aborted) {
        destroyExchange(clientReq as ClientReq, res);
        if (!settled) {
          settled = true;
          signal.removeEventListener('abort', onAbort);
          reject(signal.reason);
        }
        return;
      }
      const list = headerListOf(res.headers);
      const status = res.statusCode ?? 200;
      timing.info.finalNetworkResponseStartTime = now();
      const redirect = status === 301 || status === 302 || status === 303 || status === 307 || status === 308;
      const empty = method === 'HEAD' || isNullBodyStatus(status);
      const location = list.get('location');
      // undici follows only when Location is present, and does not decode that body.
      const willFollow = redirect && redirectMode === 'follow' && location !== null && location !== '';
      const drop = empty || willFollow || (redirect && redirectMode === 'error');
      if (!willFollow) timing.status = status;
      let codings: string[] | null = [];
      if (!willFollow && !drop) {
        try {
          codings = contentCodings(list);
        } catch (error) {
          destroyExchange(clientReq as ClientReq, res);
          settled = true;
          signal.removeEventListener('abort', onAbort);
          reject(networkError(error));
          return;
        }
      }
      if (willFollow) {
        // undici counts what a redirect carries.
        res.on('data', (chunk) => {
          const { length } = typeof chunk === 'string' ? Buffer.from(chunk) : chunk;
          timing.info.encodedBodySize += length;
        });
      }
      if (drop) res.resume();
      const stream = drop ? null : responseBody(res, willFollow ? [] : codings, signal, clientReq as ClientReq, timing);
      settled = true;
      signal.removeEventListener('abort', onAbort);
      resolve({
        status,
        statusText: res.statusMessage ?? '',
        headers: list,
        body: stream,
        discard() {
          signal.removeEventListener('abort', onAbort);
          if (stream !== null) stream.cancel().catch(() => {});
          else destroyExchange(clientReq as ClientReq, res);
        },
      });
    }) as ClientReq;
    const onAbort = (): void => {
      if (!settled) {
        settled = true;
        reject(signal.reason);
      }
      destroyExchange(clientReq, res);
    };
    signal.addEventListener('abort', onAbort, { once: true });
    clientReq.on('error', (err: Error) => {
      if (settled) return;
      settled = true;
      signal.removeEventListener('abort', onAbort);
      reject(signal.aborted ? signal.reason : networkError(err));
    });
    if (body !== null && body.byteLength > 0) {
      clientReq.write(Buffer.from(body.buffer, body.byteOffset, body.byteLength));
    }
    clientReq.end();
  });
}

/** What a fetch tells `performance` of, once. */
class ResourceTiming {
  readonly info: FetchTimingInfo;
  readonly #name: string;
  /** The response's, once there is one: 0 until then. */
  status = 0;
  #reported = false;

  constructor(name: string) {
    this.#name = name;
    const startTime = now();
    this.info = {
      startTime,
      redirectStartTime: 0,
      redirectEndTime: 0,
      postRedirectStartTime: startTime,
      finalServiceWorkerStartTime: 0,
      finalNetworkRequestStartTime: 0,
      finalNetworkResponseStartTime: 0,
      endTime: 0,
      encodedBodySize: 0,
      decodedBodySize: 0,
      finalConnectionTimingInfo: null,
    };
  }

  /** A redirect is followed. */
  redirected(): void {
    const { info } = this;
    info.redirectEndTime = info.postRedirectStartTime = now();
    if (info.redirectStartTime === 0) info.redirectStartTime = info.startTime;
  }

  report(): void {
    if (this.#reported) return;
    this.#reported = true;
    const { info } = this;
    info.endTime = now();
    // undici's, which does not time the connection.
    const at = info.postRedirectStartTime;
    info.finalConnectionTimingInfo = {
      domainLookupStartTime: at,
      domainLookupEndTime: at,
      connectionStartTime: at,
      connectionEndTime: at,
      secureConnectionStartTime: at,
    };
    const { markResourceTiming } = require('node:internal/perf/resource_timing') as typeof import('node:internal/perf/resource_timing');
    markResourceTiming(info, this.#name, 'fetch', globalThis, '', undefined, this.status);
  }
}

// The URL a redirect names, against the one that gave it, or null if it names none.
function redirectTarget(location: string | null, current: URL): URL | null {
  if (location === null) return null;
  let text = location;
  for (let i = 0; i < text.length; i++) {
    const unit = StringPrototypeCharCodeAt(text, i);
    if (unit < 32 || unit > 126) {
      // The bytes were UTF-8, read as latin1.
      text = Buffer.from(location, 'latin1').toString('utf8');
      break;
    }
  }
  let target: URL;
  try {
    target = new URL(text, current);
  } catch (error) {
    throw networkError(error);
  }
  if (!target.hash) target.hash = current.hash;
  return target;
}

const requestBodyHeaders = new SafeSet<string>([
  'content-encoding', 'content-language', 'content-location', 'content-type', 'content-length',
]);
const originHeaders = new SafeSet<string>(['authorization', 'proxy-authorization', 'cookie', 'host']);

function withoutHeaders(headers: Record<string, string>, dropped: Set<string>): Record<string, string> {
  const kept: Record<string, string> = {};
  const names = ObjectKeys(headers);
  for (let i = 0; i < names.length; i++) {
    if (!dropped.has(StringPrototypeToLowerCase(names[i]))) kept[names[i]] = headers[names[i]];
  }
  return kept;
}

function hasHeader(headers: Record<string, string>, name: string): boolean {
  return headerValue(headers, name) !== null;
}

function headerValue(headers: Record<string, string>, name: string): string | null {
  const names = ObjectKeys(headers);
  for (let i = 0; i < names.length; i++) {
    if (StringPrototypeToLowerCase(names[i]) === name) return headers[names[i]];
  }
  return null;
}

// undici writes host and connection first, then the request headers. Defaults
// are added only when the caller did not send them.
function withDefaultHeaders(headers: Record<string, string>, url: URL, mode: string): Record<string, string> {
  const out: Record<string, string> = {};
  out.host = url.host;
  out.connection = headerValue(headers, 'connection') ?? 'keep-alive';
  const names = ObjectKeys(headers);
  // content-length goes last, after the defaults.
  const length = headerValue(headers, 'content-length');
  for (let i = 0; i < names.length; i++) {
    const lower = StringPrototypeToLowerCase(names[i]);
    if (lower !== 'host' && lower !== 'connection' && lower !== 'content-length') out[names[i]] = headers[names[i]];
  }
  if (!hasHeader(out, 'accept')) out.accept = '*/*';
  if (!hasHeader(out, 'accept-language')) out['accept-language'] = '*';
  if (!hasHeader(out, 'sec-fetch-mode')) out['sec-fetch-mode'] = mode;
  if (!hasHeader(out, 'user-agent')) out['user-agent'] = 'node';
  if (hasHeader(out, 'range') && !hasHeader(out, 'accept-encoding')) out['accept-encoding'] = 'identity';
  if (!hasHeader(out, 'accept-encoding')) {
    out['accept-encoding'] = url.protocol === 'https:' ? 'br, gzip, deflate, zstd' : 'gzip, deflate';
  }
  if (length !== null) out['content-length'] = length;
  return out;
}

// Fetch's HTTP fetch, with its redirects, as undici does them.
async function httpFetch(req: Request, first: URL): Promise<Response> {
  const timing = new ResourceTiming(first.href);
  try {
    return await followedFetch(req, first, timing);
  } catch (error) {
    if (!req.signal.aborted) timing.report();
    throw error;
  }
}

async function followedFetch(req: Request, first: URL, timing: ResourceTiming): Promise<Response> {
  const own = requestOwner(req);
  // A streamed body cannot be sent a second time.
  const streamed = own.body !== null && own.body.source === null;
  let body = own.body === null ? null : await consume(own);
  if (req.signal.aborted) throw req.signal.reason;
  let method = req.method;
  let headers = listOfHeaders(own.headers).written();
  if (!listOfHeaders(own.headers).has('content-length')) {
    if (body !== null && !streamed) headers['content-length'] = String(body.byteLength);
    else if (body === null && (method === 'POST' || method === 'PUT')) headers['content-length'] = '0';
  }
  let url = first;
  let redirects = 0;
  // Set once a redirect leaves the first URL's origin, and kept from then on.
  let tainted = false;
  while (true) {
    if (req.signal.aborted) throw req.signal.reason;
    const sent = withDefaultHeaders(headers, url, req.mode);
    timing.info.finalNetworkRequestStartTime = now();
    const result = await roundTrip(url, method, sent, body, req.signal, req.redirect, timing);
    const { status } = result;
    let next: URL | null = null;
    if (status === 301 || status === 302 || status === 303 || status === 307 || status === 308) {
      if (req.redirect === 'error') {
        result.discard();
        throw networkError('unexpected redirect');
      }
      if (req.redirect === 'follow') next = redirectTarget(result.headers.get('location'), url);
    }
    if (next === null) {
      if (result.body === null) timing.report();
      // The response's URL is without its fragment.
      const final = new URL(url.href);
      final.hash = '';
      // A `no-cors` request shows nothing of another origin's answer.
      const opaque = tainted && req.mode === 'no-cors';
      if (opaque) result.discard();
      const response = opaque
        ? receivedResponse(final.href, 0, '', new HeaderList(), null)
        : receivedResponse(
          final.href, status, result.statusText, result.headers, method === 'HEAD' ? null : result.body);
      const state = stateOf(response);
      state.redirected = redirects > 0;
      if (tainted) state.type = opaque ? 'opaque' : 'cors';
      return response;
    }
    result.discard();
    if (next.protocol !== 'http:' && next.protocol !== 'https:') {
      throw networkError('URL scheme must be a HTTP(S) scheme');
    }
    if (redirects === 20) throw networkError('redirect count exceeded');
    redirects++;
    if (req.mode === 'cors' && (next.username || next.password)) {
      throw networkError('cross origin not allowed for request mode "cors"');
    }
    if (status !== 303 && streamed) throw networkError(new Error());
    if (((status === 301 || status === 302) && method === 'POST') ||
        (status === 303 && method !== 'GET' && method !== 'HEAD')) {
      method = 'GET';
      body = null;
      headers = withoutHeaders(headers, requestBodyHeaders);
    }
    if (next.origin !== url.origin) headers = withoutHeaders(headers, originHeaders);
    if (next.origin !== first.origin) {
      if (req.mode === 'same-origin') throw networkError('request mode cannot be "same-origin"');
      tainted = true;
    }
    timing.redirected();
    url = next;
  }
}

iteratorMixin('Headers', Headers, headerPairs);
iteratorMixin('FormData', FormData, formEntries);
mixinBody(Request, requestOwner);
mixinBody(Response, responseOwner);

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

export default { Headers, Request, Response, FormData, fetch };
