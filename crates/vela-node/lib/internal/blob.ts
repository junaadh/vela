// WHATWG Blob & File implementation for Vela (Node.js lib/internal/blob.js / lib/internal/file.js).

import { codes } from 'node:internal/errors';
import { messaging_clone_symbol, messaging_deserialize_symbol } from 'node:internal/per_context/domexception';
import { customInspectSymbol, loadFor, makeEnumerable } from 'node:internal/util';
import { inspect, type InspectOptionsStylized } from 'node:internal/util/inspect';
import { isAnyArrayBuffer, isArrayBufferView } from 'node:internal/util/types';
import { validateDictionary } from 'node:internal/validators';

const {
  ArrayBuffer,
  ArrayPrototypePush,
  DateNow,
  MathMax,
  MathMin,
  MathTrunc,
  Number,
  NumberIsNaN,
  ObjectDefineProperty,
  PromiseResolve,
  ReflectGet,
  RegExpPrototypeExec,
  String,
  StringPrototypeCharCodeAt,
  StringPrototypeReplace,
  StringPrototypeToLowerCase,
  Symbol,
  SymbolIterator,
  SymbolToStringTag,
  Uint8Array,
  ObjectGetOwnPropertyDescriptor,
  PromiseReject,
} = primordials;

const {
  ERR_INVALID_ARG_TYPE,
  ERR_INVALID_ARG_VALUE,
  ERR_INVALID_STATE,
  ERR_INVALID_THIS,
  ERR_MISSING_ARGS,
} = codes;

// Web IDL `long long` rejects BigInt and Symbol instead of coercing them.
function blobSliceIndex(value: unknown, name: string, fallback: number): number {
  if (value === undefined) return fallback;
  if (typeof value === 'bigint' || typeof value === 'symbol') {
    const kind = typeof value === 'bigint' ? 'BigInt' : 'Symbol';
    const err = new ERR_INVALID_ARG_TYPE(name, 'number', value) as TypeError & { message: string };
    err.message = `${name} is a ${kind} and cannot be converted to a number.`;
    throw err;
  }
  let rel = MathTrunc(Number(value));
  if (NumberIsNaN(rel)) rel = 0;
  return rel;
}

const kBlobData: unique symbol = Symbol('kBlobData') as typeof kBlobData;
export const kBlobType: unique symbol = Symbol('kBlobType') as typeof kBlobType;
const kBlobFile: unique symbol = Symbol('kBlobFile') as typeof kBlobFile;
const kBlobParts: unique symbol = Symbol('kBlobParts') as typeof kBlobParts;

interface FileBlobSource {
  path: string;
  offset: number;
  length: number;
  size: number;
  mtimeMs: number;
}

interface FsSync {
  statSync(path: string): { size: number; mtimeMs: number };
  readFileSync(path: string): Uint8Array;
}

function fsSync(): FsSync {
  return require('node:fs') as FsSync;
}

type ReadableStreamModule = {
  ReadableStream: new (source: {
    type?: string;
    pull?: (controller: { enqueue(chunk: Uint8Array): void; close(): void; error(reason: unknown): void }) => void;
  }) => unknown;
};
const loadReadableStream = loadFor(['stream', 'textStream'], () => require('node:internal/webstreams/readablestream') as ReadableStreamModule);
const loadTextDecoderStream = loadFor(['textStream'], () => require('node:internal/webstreams/encoding') as {
  TextDecoderStream: new () => unknown;
});

function notReadable(): Error {
  return new DOMException('The blob could not be read', 'NotReadableError');
}

function readFileBlob(file: FileBlobSource): Uint8Array {
  const fs = fsSync();
  let stats: { size: number; mtimeMs: number };
  try {
    stats = fs.statSync(file.path);
  } catch {
    throw notReadable();
  }
  if (stats.size !== file.size || stats.mtimeMs !== file.mtimeMs) {
    throw notReadable();
  }
  const bytes = fs.readFileSync(file.path);
  const view = bytes instanceof Uint8Array ? bytes : new Uint8Array(bytes);
  return view.subarray(file.offset, file.offset + file.length);
}

export function blobBytes(blob: Blob): Uint8Array {
  const file = blob[kBlobFile];
  return file !== undefined ? readFileBlob(file) : blob[kBlobData];
}

const DISALLOWED_TYPE_CHAR = /[^\x20-\x7e]/;

function normalizeType(type: unknown): string {
  if (type === undefined) return '';
  const str = String(type);
  if (RegExpPrototypeExec(DISALLOWED_TYPE_CHAR, str) !== null) {
    return '';
  }
  return StringPrototypeToLowerCase(str);
}

function normalizeLineEndings(str: string): string {
  const native = process.platform === 'win32' ? '\r\n' : '\n';
  return StringPrototypeReplace(str, /\r\n|\r|\n/g, native);
}

export interface BlobOptions {
  type?: string;
  endings?: 'transparent' | 'native';
}

export interface FileOptions extends BlobOptions {
  lastModified?: number;
}

function requireBlob(value: unknown): asserts value is Blob {
  if (!isBlob(value)) throw new ERR_INVALID_THIS('Blob');
}

/** What a clone of a Blob or File is made from. */
interface BlobData {
  bytes: Uint8Array;
  type: string;
  name?: string;
  lastModified?: number;
}

export class Blob {
  [kBlobData]: Uint8Array;
  [kBlobType]: string;
  [kBlobFile]: FileBlobSource | undefined;
  [kBlobParts]: Uint8Array[];

  constructor(sources: Iterable<unknown> = [], options: BlobOptions | undefined = undefined) {
    // Web IDL dictionaries accept objects and functions, and read inherited keys.
    validateDictionary(options, 'options');
    const endings = options?.endings ?? 'transparent';
    if (endings !== 'transparent' && endings !== 'native') {
      throw new ERR_INVALID_ARG_VALUE('options.endings', endings);
    }
    const type = normalizeType(options?.type);

    if (
      sources === null ||
      typeof sources !== 'object' ||
      typeof ReflectGet(sources, SymbolIterator) !== 'function'
    ) {
      throw new ERR_INVALID_ARG_TYPE('sources', 'Iterable', sources);
    }

    const chunks: Uint8Array[] = [];
    let total = 0;
    for (const part of sources) {
      let bytes: Uint8Array;
      if (isBlob(part)) {
        bytes = blobBytes(part);
      } else if (isArrayBufferView(part)) {
        bytes = new Uint8Array(part.buffer, part.byteOffset, part.byteLength);
      } else if (isAnyArrayBuffer(part)) {
        bytes = new Uint8Array(part);
      } else {
        const str = endings === 'native' ? normalizeLineEndings(String(part)) : String(part);
        bytes = new TextEncoder().encode(str);
      }
      if (bytes.byteLength > 0) {
        ArrayPrototypePush(chunks, bytes);
        total += bytes.byteLength;
      }
    }

    const combined = new Uint8Array(total);
    let offset = 0;
    for (let i = 0; i < chunks.length; i++) {
      combined.set(chunks[i], offset);
      offset += chunks[i].byteLength;
    }

    this[kBlobData] = combined;
    this[kBlobType] = type;
    this[kBlobFile] = undefined;
    this[kBlobParts] = chunks;
  }

  get size(): number {
    requireBlob(this);
    const file = this[kBlobFile];
    return file !== undefined ? file.length : this[kBlobData].byteLength;
  }

  get type(): string {
    requireBlob(this);
    return this[kBlobType];
  }

  [customInspectSymbol](depth: number | null, options: InspectOptionsStylized): string | this {
    if (typeof depth === 'number' && depth < 0) return this;
    const opts = {
      ...options,
      depth: options.depth == null ? null : options.depth - 1,
    };
    return `Blob ${inspect({
      size: this.size,
      type: this.type,
    }, opts)}`;
  }

  slice(start: number | undefined = undefined, end: number | undefined = undefined,
    contentType: string | undefined = undefined): Blob {
    requireBlob(this);
    const file = this[kBlobFile];
    const len = file !== undefined ? file.length : this[kBlobData].byteLength;
    let relStart = blobSliceIndex(start, 'start', 0);
    relStart = relStart < 0 ? MathMax(len + relStart, 0) : MathMin(relStart, len);

    let relEnd = blobSliceIndex(end, 'end', len);
    relEnd = relEnd < 0 ? MathMax(len + relEnd, 0) : MathMin(relEnd, len);

    const span = MathMax(relEnd - relStart, 0);
    const blob = new Blob([], { type: contentType !== undefined ? normalizeType(contentType) : '' });
    if (file !== undefined) {
      blob[kBlobFile] = {
        path: file.path,
        offset: file.offset + relStart,
        length: span,
        size: file.size,
        mtimeMs: file.mtimeMs,
      };
      return blob;
    }
    blob[kBlobData] = this[kBlobData].slice(relStart, relStart + span);
    blob[kBlobParts] = blob[kBlobData].byteLength > 0 ? [blob[kBlobData]] : [];
    return blob;
  }

  // The structured clone hooks, as Node has them.
  [messaging_clone_symbol](): { data: BlobData; deserializeInfo: string } {
    requireBlob(this);
    if (this[kBlobFile] !== undefined) {
      throw new ERR_INVALID_STATE('File-backed Blobs are not cloneable');
    }
    return {
      data: { bytes: this[kBlobData], type: this[kBlobType] },
      deserializeInfo: 'internal/blob:TransferableBlob',
    };
  }

  [messaging_deserialize_symbol](data: BlobData): void {
    this[kBlobData] = data.bytes;
    this[kBlobType] = data.type;
    this[kBlobFile] = undefined;
    this[kBlobParts] = data.bytes.byteLength > 0 ? [data.bytes] : [];
  }

  arrayBuffer(): Promise<ArrayBuffer> {
    try {
      requireBlob(this);
      const data = blobBytes(this);
      const copy = new Uint8Array(data.byteLength);
      copy.set(data);
      return PromiseResolve(copy.buffer);
    } catch (error) {
      return PromiseReject(error);
    }
  }

  bytes(): Promise<Uint8Array> {
    try {
      requireBlob(this);
      const data = blobBytes(this);
      const copy = new Uint8Array(data.byteLength);
      copy.set(data);
      return PromiseResolve(copy);
    } catch (error) {
      return PromiseReject(error);
    }
  }

  text(): Promise<string> {
    try {
      requireBlob(this);
      return PromiseResolve(new TextDecoder().decode(blobBytes(this)));
    } catch (error) {
      return PromiseReject(error);
    }
  }

  stream(): unknown {
    requireBlob(this);
    const { ReadableStream } = loadReadableStream();
    const blob = this;
    const file = this[kBlobFile];
    let index = 0;
    let fileOffset = 0;
    const chunkSize = 65536;
    return new ReadableStream({
      type: 'bytes',
      pull(controller) {
        try {
          if (file !== undefined) {
            const data = readFileBlob(file);
            if (fileOffset >= data.byteLength) {
              controller.close();
              return;
            }
            const end = MathMin(fileOffset + chunkSize, data.byteLength);
            const copy = new Uint8Array(end - fileOffset);
            copy.set(data.subarray(fileOffset, end));
            fileOffset = end;
            controller.enqueue(copy);
            if (fileOffset >= data.byteLength) controller.close();
            return;
          }
          const parts = blob[kBlobParts];
          while (index < parts.length && parts[index].byteLength === 0) index++;
          if (index >= parts.length) {
            controller.close();
            return;
          }
          const part = parts[index++];
          const copy = new Uint8Array(part.byteLength);
          copy.set(part);
          controller.enqueue(copy);
          if (index >= parts.length) controller.close();
        } catch (error) {
          controller.error(error);
        }
      },
    });
  }

  textStream(): unknown {
    requireBlob(this);
    const { TextDecoderStream } = loadTextDecoderStream();
    const stream = this.stream() as { pipeThrough(transform: unknown): unknown };
    return stream.pipeThrough(new TextDecoderStream());
  }
}

ObjectDefineProperty(Blob.prototype, SymbolToStringTag, {
  __proto__: null,
  value: 'Blob',
  writable: false,
  enumerable: false,
  configurable: true,
});
// Node marks these prototype properties enumerable (`kEnumerableProperty`).
makeEnumerable(Blob.prototype, ['size', 'type', 'slice', 'stream', 'textStream', 'text', 'arrayBuffer', 'bytes']);

export class File extends Blob {
  #name: string;
  #lastModified: number;

  constructor(sources: Iterable<unknown>, fileName: string, options: FileOptions | undefined = undefined) {
    if (arguments.length < 2) {
      throw new ERR_MISSING_ARGS('sources', 'fileName');
    }
    super(sources, options);
    this.#name = String(fileName);
    const lm = options?.lastModified;
    if (lm === undefined) {
      this.#lastModified = DateNow();
    } else {
      const n = Number(lm);
      this.#lastModified = NumberIsNaN(n) ? 0 : MathTrunc(n);
    }
  }

  get name(): string {
    return this.#name;
  }

  get lastModified(): number {
    return this.#lastModified;
  }

  override [messaging_clone_symbol](): { data: BlobData; deserializeInfo: string } {
    const { data } = super[messaging_clone_symbol]();
    data.name = this.#name;
    data.lastModified = this.#lastModified;
    return { data, deserializeInfo: 'internal/file:TransferableFile' };
  }

  override [messaging_deserialize_symbol](data: BlobData): void {
    super[messaging_deserialize_symbol](data);
    this.#name = data.name as string;
    this.#lastModified = data.lastModified as number;
  }

  [customInspectSymbol](depth: number | null, options: InspectOptionsStylized): string | this {
    if (typeof depth === 'number' && depth < 0) return this;
    const opts = {
      ...options,
      depth: options.depth == null ? null : options.depth - 1,
    };
    return `File ${inspect({
      size: this.size,
      type: this.type,
      name: this.name,
      lastModified: this.lastModified,
    }, opts)}`;
  }
}

ObjectDefineProperty(File.prototype, SymbolToStringTag, {
  __proto__: null,
  value: 'File',
  writable: false,
  enumerable: false,
  configurable: true,
});
for (const name of ['name', 'lastModified']) {
  const desc = ObjectGetOwnPropertyDescriptor(File.prototype, name);
  if (desc !== undefined) {
    desc.enumerable = true;
    ObjectDefineProperty(File.prototype, name, desc);
  }
}

export function isBlob(value: unknown): value is Blob {
  return typeof value === 'object' && value !== null && kBlobData in value;
}

export function isFileBackedBlob(blob: Blob): boolean {
  return blob[kBlobFile] !== undefined;
}

export function cloneBlob(blob: Blob): Blob {
  if (blob[kBlobFile] !== undefined) {
    throw new ERR_INVALID_STATE('File-backed Blobs are not cloneable');
  }
  const data = blob[kBlobData].slice();
  const parts = data.byteLength > 0 ? [data] : [];
  if (blob instanceof File) {
    const out = new File([], blob.name, { type: blob.type, lastModified: blob.lastModified });
    out[kBlobData] = data;
    out[kBlobParts] = parts;
    return out;
  }
  const out = new Blob([], { type: blob.type });
  out[kBlobData] = data;
  out[kBlobParts] = parts;
  return out;
}

// Keep unused import check happy if StringPrototypeCharCodeAt is unused
void StringPrototypeCharCodeAt;

export function createBlobFromFilePath(path: string, options?: { type?: string }): Blob {
  const stats = fsSync().statSync(path);
  const blob = new Blob([], { type: options?.type });
  blob[kBlobFile] = {
    path,
    offset: 0,
    length: Number(stats.size),
    size: Number(stats.size),
    mtimeMs: Number(stats.mtimeMs),
  };
  return blob;
}

const mod = { Blob, File, isBlob, cloneBlob, createBlobFromFilePath, isFileBackedBlob };
export default mod;
export { mod as 'module.exports' };
