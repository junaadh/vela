// WHATWG Blob & File implementation for Vela (Node.js lib/internal/blob.js / lib/internal/file.js).

import { codes } from 'node:internal/errors';
import { isAnyArrayBuffer, isArrayBufferView } from 'node:internal/util/types';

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
} = primordials;

const {
  ERR_INVALID_ARG_TYPE,
  ERR_INVALID_ARG_VALUE,
  ERR_MISSING_ARGS,
} = codes;

const kBlobData: unique symbol = Symbol('kBlobData') as typeof kBlobData;
const kBlobType: unique symbol = Symbol('kBlobType') as typeof kBlobType;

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

export class Blob {
  [kBlobData]: Uint8Array;
  [kBlobType]: string;

  constructor(sources: Iterable<unknown> = [], options?: BlobOptions) {
    if (options !== undefined && options !== null && typeof options !== 'object') {
      throw new ERR_INVALID_ARG_TYPE('options', 'Object', options);
    }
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
        bytes = part[kBlobData];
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
  }

  get size(): number {
    return this[kBlobData].byteLength;
  }

  get type(): string {
    return this[kBlobType];
  }

  slice(start?: number, end?: number, contentType?: string): Blob {
    const len = this[kBlobData].byteLength;
    let relStart = start === undefined ? 0 : MathTrunc(Number(start));
    if (NumberIsNaN(relStart)) relStart = 0;
    relStart = relStart < 0 ? MathMax(len + relStart, 0) : MathMin(relStart, len);

    let relEnd = end === undefined ? len : MathTrunc(Number(end));
    if (NumberIsNaN(relEnd)) relEnd = 0;
    relEnd = relEnd < 0 ? MathMax(len + relEnd, 0) : MathMin(relEnd, len);

    const span = MathMax(relEnd - relStart, 0);
    const sliced = this[kBlobData].slice(relStart, relStart + span);
    const blob = new Blob([], { type: contentType !== undefined ? normalizeType(contentType) : '' });
    blob[kBlobData] = sliced;
    return blob;
  }

  arrayBuffer(): Promise<ArrayBuffer> {
    const copy = new Uint8Array(this[kBlobData].byteLength);
    copy.set(this[kBlobData]);
    return PromiseResolve(copy.buffer);
  }

  bytes(): Promise<Uint8Array> {
    const copy = new Uint8Array(this[kBlobData].byteLength);
    copy.set(this[kBlobData]);
    return PromiseResolve(copy);
  }

  text(): Promise<string> {
    return PromiseResolve(new TextDecoder().decode(this[kBlobData]));
  }

  stream(): unknown {
    const { ReadableStream } = require('node:stream/web') as {
      ReadableStream: new (source: {
        type?: string;
        start?: (controller: { enqueue(chunk: Uint8Array): void; close(): void }) => void;
      }) => unknown;
    };
    const data = this[kBlobData];
    return new ReadableStream({
      start(controller) {
        if (data.byteLength > 0) {
          const copy = new Uint8Array(data.byteLength);
          copy.set(data);
          controller.enqueue(copy);
        }
        controller.close();
      },
    });
  }
}

ObjectDefineProperty(Blob.prototype, SymbolToStringTag, {
  __proto__: null,
  value: 'Blob',
  writable: false,
  enumerable: false,
  configurable: true,
});

export class File extends Blob {
  #name: string;
  #lastModified: number;

  constructor(sources: Iterable<unknown>, fileName: string, options?: FileOptions) {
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
}

ObjectDefineProperty(File.prototype, SymbolToStringTag, {
  __proto__: null,
  value: 'File',
  writable: false,
  enumerable: false,
  configurable: true,
});

export function isBlob(value: unknown): value is Blob {
  return typeof value === 'object' && value !== null && kBlobData in value;
}

export function cloneBlob(blob: Blob): Blob {
  const data = blob[kBlobData].slice();
  if (blob instanceof File) {
    const out = new File([], blob.name, { type: blob.type, lastModified: blob.lastModified });
    out[kBlobData] = data;
    return out;
  }
  const out = new Blob([], { type: blob.type });
  out[kBlobData] = data;
  return out;
}

// Keep unused import check happy if StringPrototypeCharCodeAt is unused
void StringPrototypeCharCodeAt;

const mod = { Blob, File, isBlob, cloneBlob };
export default mod;
export { mod as 'module.exports' };
