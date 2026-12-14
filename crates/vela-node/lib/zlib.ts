import { Buffer, kMaxLength } from 'node:buffer';
import { Transform } from 'node:stream';
import type { TransformCallback, TransformOptions } from 'node:internal/streams/transform';
import { codes as errorCodes } from 'node:internal/errors';
import { isArrayBufferView, isAnyArrayBuffer } from 'node:internal/util/types';
import {
  process as hostProcess,
  processAsync as hostProcessAsync,
  crc32 as hostCrc32,
} from 'vela:node/zlib';

const {
  ArrayPrototypePush,
  Error,
  NumberIsFinite,
  NumberIsInteger,
  ObjectFreeze,
  ObjectSetPrototypeOf,
  Uint8Array,
} = primordials;

const {
  ERR_BUFFER_TOO_LARGE,
  ERR_INVALID_ARG_TYPE,
  ERR_INVALID_ARG_VALUE,
  ERR_OUT_OF_RANGE,
} = errorCodes;

export const constants = ObjectFreeze({
  Z_NO_FLUSH: 0,
  Z_PARTIAL_FLUSH: 1,
  Z_SYNC_FLUSH: 2,
  Z_FULL_FLUSH: 3,
  Z_FINISH: 4,
  Z_BLOCK: 5,
  Z_TREES: 6,

  Z_OK: 0,
  Z_STREAM_END: 1,
  Z_NEED_DICT: 2,
  Z_ERRNO: -1,
  Z_STREAM_ERROR: -2,
  Z_DATA_ERROR: -3,
  Z_MEM_ERROR: -4,
  Z_BUF_ERROR: -5,
  Z_VERSION_ERROR: -6,

  Z_NO_COMPRESSION: 0,
  Z_BEST_SPEED: 1,
  Z_BEST_COMPRESSION: 9,
  Z_DEFAULT_COMPRESSION: -1,

  Z_FILTERED: 1,
  Z_HUFFMAN_ONLY: 2,
  Z_RLE: 3,
  Z_FIXED: 4,
  Z_DEFAULT_STRATEGY: 0,

  Z_DEFAULT_WINDOWBITS: 15,
  Z_MIN_WINDOWBITS: 8,
  Z_MAX_WINDOWBITS: 15,

  Z_DEFAULT_CHUNK: 16 * 1024,
  Z_MIN_CHUNK: 64,
  Z_MAX_CHUNK: Infinity,

  Z_DEFAULT_MEMLEVEL: 8,
  Z_MIN_MEMLEVEL: 1,
  Z_MAX_MEMLEVEL: 9,

  Z_MIN_LEVEL: -1,
  Z_MAX_LEVEL: 9,
  Z_DEFAULT_LEVEL: -1,

  DEFLATE: 1,
  INFLATE: 2,
  GZIP: 3,
  GUNZIP: 4,
  DEFLATERAW: 5,
  INFLATERAW: 6,
  UNZIP: 7,
});

export const Z_NO_FLUSH = constants.Z_NO_FLUSH;
export const Z_PARTIAL_FLUSH = constants.Z_PARTIAL_FLUSH;
export const Z_SYNC_FLUSH = constants.Z_SYNC_FLUSH;
export const Z_FULL_FLUSH = constants.Z_FULL_FLUSH;
export const Z_FINISH = constants.Z_FINISH;
export const Z_BLOCK = constants.Z_BLOCK;
export const Z_TREES = constants.Z_TREES;
export const Z_OK = constants.Z_OK;
export const Z_STREAM_END = constants.Z_STREAM_END;
export const Z_NEED_DICT = constants.Z_NEED_DICT;
export const Z_ERRNO = constants.Z_ERRNO;
export const Z_STREAM_ERROR = constants.Z_STREAM_ERROR;
export const Z_DATA_ERROR = constants.Z_DATA_ERROR;
export const Z_MEM_ERROR = constants.Z_MEM_ERROR;
export const Z_BUF_ERROR = constants.Z_BUF_ERROR;
export const Z_VERSION_ERROR = constants.Z_VERSION_ERROR;
export const Z_NO_COMPRESSION = constants.Z_NO_COMPRESSION;
export const Z_BEST_SPEED = constants.Z_BEST_SPEED;
export const Z_BEST_COMPRESSION = constants.Z_BEST_COMPRESSION;
export const Z_DEFAULT_COMPRESSION = constants.Z_DEFAULT_COMPRESSION;
export const Z_FILTERED = constants.Z_FILTERED;
export const Z_HUFFMAN_ONLY = constants.Z_HUFFMAN_ONLY;
export const Z_RLE = constants.Z_RLE;
export const Z_FIXED = constants.Z_FIXED;
export const Z_DEFAULT_STRATEGY = constants.Z_DEFAULT_STRATEGY;
export const Z_DEFAULT_WINDOWBITS = constants.Z_DEFAULT_WINDOWBITS;
export const Z_MIN_WINDOWBITS = constants.Z_MIN_WINDOWBITS;
export const Z_MAX_WINDOWBITS = constants.Z_MAX_WINDOWBITS;
export const Z_DEFAULT_CHUNK = constants.Z_DEFAULT_CHUNK;
export const Z_MIN_CHUNK = constants.Z_MIN_CHUNK;
export const Z_MAX_CHUNK = constants.Z_MAX_CHUNK;
export const Z_DEFAULT_MEMLEVEL = constants.Z_DEFAULT_MEMLEVEL;
export const Z_MIN_MEMLEVEL = constants.Z_MIN_MEMLEVEL;
export const Z_MAX_MEMLEVEL = constants.Z_MAX_MEMLEVEL;
export const Z_MIN_LEVEL = constants.Z_MIN_LEVEL;
export const Z_MAX_LEVEL = constants.Z_MAX_LEVEL;
export const Z_DEFAULT_LEVEL = constants.Z_DEFAULT_LEVEL;
export const DEFLATE = constants.DEFLATE;
export const INFLATE = constants.INFLATE;
export const GZIP = constants.GZIP;
export const GUNZIP = constants.GUNZIP;
export const DEFLATERAW = constants.DEFLATERAW;
export const INFLATERAW = constants.INFLATERAW;
export const UNZIP = constants.UNZIP;

export const codes: Readonly<Record<string | number, string | number>> = ObjectFreeze({
  Z_OK: 0,
  Z_STREAM_END: 1,
  Z_NEED_DICT: 2,
  Z_ERRNO: -1,
  Z_STREAM_ERROR: -2,
  Z_DATA_ERROR: -3,
  Z_MEM_ERROR: -4,
  Z_BUF_ERROR: -5,
  Z_VERSION_ERROR: -6,
  0: 'Z_OK',
  1: 'Z_STREAM_END',
  2: 'Z_NEED_DICT',
  [-1]: 'Z_ERRNO',
  [-2]: 'Z_STREAM_ERROR',
  [-3]: 'Z_DATA_ERROR',
  [-4]: 'Z_MEM_ERROR',
  [-5]: 'Z_BUF_ERROR',
  [-6]: 'Z_VERSION_ERROR',
});

export type InputType = string | ArrayBufferView | ArrayBuffer;

export interface ZlibOptions extends Omit<TransformOptions, 'flush'> {
  flush?: number;
  finishFlush?: number;
  chunkSize?: number;
  windowBits?: number;
  level?: number;
  memLevel?: number;
  strategy?: number;
  dictionary?: ArrayBufferView | ArrayBuffer;
  info?: boolean;
  maxOutputLength?: number;
}

export interface ZlibError extends Error {
  errno: number;
  code: string;
}

export type CompressCallback = (
  error: Error | null,
  result?: Buffer | { buffer: Buffer; engine: ZlibBase },
) => void;

const ERRNO_CODES: Record<number, string> = {
  [-1]: 'Z_ERRNO',
  [-2]: 'Z_STREAM_ERROR',
  [-3]: 'Z_DATA_ERROR',
  [-4]: 'Z_MEM_ERROR',
  [-5]: 'Z_BUF_ERROR',
  [-6]: 'Z_VERSION_ERROR',
};

function makeZlibError(errno: number, message: string): ZlibError {
  const err = new Error(message || 'zlib error') as ZlibError;
  err.errno = errno;
  err.code = ERRNO_CODES[errno] ?? 'Z_ERRNO';
  return err;
}

function validateNumberRange(
  value: unknown,
  name: string,
  min: number,
  max: number,
): number {
  if (typeof value !== 'number') {
    throw new ERR_INVALID_ARG_TYPE(name, 'number', value);
  }
  if (!NumberIsFinite(value)) {
    throw new ERR_OUT_OF_RANGE(name, 'a finite number', value);
  }
  if (value < min || value > max) {
    throw new ERR_OUT_OF_RANGE(name, `>= ${min} and <= ${max}`, value);
  }
  return value;
}

function validateOptions(
  opts: ZlibOptions | undefined,
  mode: number,
): {
  level: number;
  maxOutputLength: number;
  info: boolean;
} {
  let level: number = constants.Z_DEFAULT_COMPRESSION;
  let maxOutputLength = kMaxLength;
  let info = false;

  if (opts === undefined || opts === null || typeof opts !== 'object') {
    return { level, maxOutputLength, info };
  }

  if (opts.chunkSize !== undefined) {
    if (typeof opts.chunkSize !== 'number') {
      throw new ERR_INVALID_ARG_TYPE('options.chunkSize', 'number', opts.chunkSize);
    }
    if (!NumberIsFinite(opts.chunkSize)) {
      throw new ERR_OUT_OF_RANGE('options.chunkSize', 'a finite number', opts.chunkSize);
    }
    if (opts.chunkSize < constants.Z_MIN_CHUNK) {
      throw new ERR_OUT_OF_RANGE('options.chunkSize', `>= ${constants.Z_MIN_CHUNK}`, opts.chunkSize);
    }
  }
  if (opts.windowBits !== undefined) {
    const isDecompress =
      mode === constants.INFLATE ||
      mode === constants.GUNZIP ||
      mode === constants.UNZIP;
    const isRaw =
      mode === constants.DEFLATERAW ||
      mode === constants.INFLATERAW;
    const minWindowBits = isRaw ? constants.Z_MIN_WINDOWBITS : 9;
    if (typeof opts.windowBits !== 'number') {
      throw new ERR_INVALID_ARG_TYPE('options.windowBits', 'number', opts.windowBits);
    }
    if (!NumberIsFinite(opts.windowBits)) {
      throw new ERR_OUT_OF_RANGE('options.windowBits', 'a finite number', opts.windowBits);
    }
    if (
      !(isDecompress && opts.windowBits === 0) &&
      (opts.windowBits < minWindowBits ||
        opts.windowBits > constants.Z_MAX_WINDOWBITS)
    ) {
      throw new ERR_OUT_OF_RANGE(
        'options.windowBits',
        `>= ${minWindowBits} and <= ${constants.Z_MAX_WINDOWBITS}`,
        opts.windowBits,
      );
    }
  }
  if (opts.level !== undefined) {
    level = validateNumberRange(
      opts.level,
      'options.level',
      constants.Z_MIN_LEVEL,
      constants.Z_MAX_LEVEL,
    );
  }
  if (opts.memLevel !== undefined) {
    validateNumberRange(
      opts.memLevel,
      'options.memLevel',
      constants.Z_MIN_MEMLEVEL,
      constants.Z_MAX_MEMLEVEL,
    );
  }
  if (opts.strategy !== undefined) {
    validateNumberRange(opts.strategy, 'options.strategy', 0, 4);
  }
  if (opts.flush !== undefined) {
    validateNumberRange(opts.flush, 'options.flush', constants.Z_NO_FLUSH, constants.Z_TREES);
  }
  if (opts.finishFlush !== undefined) {
    validateNumberRange(
      opts.finishFlush,
      'options.finishFlush',
      constants.Z_NO_FLUSH,
      constants.Z_TREES,
    );
  }
  if (opts.maxOutputLength !== undefined) {
    if (typeof opts.maxOutputLength !== 'number') {
      throw new ERR_INVALID_ARG_TYPE('options.maxOutputLength', 'number', opts.maxOutputLength);
    }
    if (!NumberIsInteger(opts.maxOutputLength) || opts.maxOutputLength < 0 || opts.maxOutputLength > kMaxLength) {
      throw new ERR_OUT_OF_RANGE('options.maxOutputLength', `>= 0 and <= ${kMaxLength}`, opts.maxOutputLength);
    }
    maxOutputLength = opts.maxOutputLength;
  }
  if (opts.info !== undefined) {
    info = Boolean(opts.info);
  }

  return { level, maxOutputLength, info };
}

function toBytes(input: unknown, name = 'buffer'): number[] {
  let u8: Uint8Array;
  if (typeof input === 'string') {
    u8 = Buffer.from(input);
  } else if (isArrayBufferView(input)) {
    u8 = new Uint8Array(input.buffer, input.byteOffset, input.byteLength);
  } else if (isAnyArrayBuffer(input)) {
    u8 = new Uint8Array(input);
  } else {
    throw new ERR_INVALID_ARG_TYPE(
      name,
      ['string', 'Buffer', 'TypedArray', 'DataView', 'ArrayBuffer'],
      input,
    );
  }
  const out: number[] = [];
  for (let i = 0; i < u8.length; i++) {
    ArrayPrototypePush(out, u8[i]);
  }
  return out;
}

function fromBytes(bytes: number[]): Buffer {
  const u8 = new Uint8Array(bytes.length);
  for (let i = 0; i < bytes.length; i++) {
    u8[i] = bytes[i];
  }
  return Buffer.from(u8.buffer, u8.byteOffset, u8.byteLength);
}

export class ZlibBase extends Transform {
  _mode: number;
  _level: number;
  _maxOutputLength: number;
  _chunks: Buffer[] = [];
  _bytesWritten = 0;
  _closed = false;
  _handle: object | null = {};

  constructor(opts: ZlibOptions | undefined, mode: number) {
    const validated = validateOptions(opts, mode);
    const streamOpts: TransformOptions | undefined =
      opts && typeof opts === 'object' ? { ...opts, flush: undefined } : undefined;
    super(streamOpts);
    this._mode = mode;
    this._level = validated.level;
    this._maxOutputLength = validated.maxOutputLength;
  }

  override _destroy(err: Error | null, callback: (error?: Error | null) => void): void {
    this._handle = null;
    this._closed = true;
    callback(err);
  }

  _processChunk(chunk: InputType, _flushFlag?: number): Buffer {
    const bytes = toBytes(chunk);
    const [code, message, outBytes] = hostProcess(this._mode, bytes, this._level);
    if (code !== 0) {
      throw makeZlibError(code, message);
    }
    if (outBytes.length > this._maxOutputLength) {
      throw new ERR_BUFFER_TOO_LARGE(this._maxOutputLength);
    }
    this._bytesWritten += bytes.length;
    return fromBytes(outBytes);
  }

  get bytesWritten(): number {
    return this._bytesWritten;
  }

  get bytesRead(): number {
    return this._bytesWritten;
  }

  override _transform(chunk: unknown, encoding: string, callback: TransformCallback): void {
    let buf: Buffer;
    if (Buffer.isBuffer(chunk)) {
      buf = chunk;
    } else if (typeof chunk === 'string') {
      buf = Buffer.from(chunk, encoding);
    } else if (isArrayBufferView(chunk)) {
      buf = Buffer.from(chunk.buffer, chunk.byteOffset, chunk.byteLength);
    } else {
      callback(new ERR_INVALID_ARG_TYPE('chunk', ['string', 'Buffer', 'TypedArray', 'DataView'], chunk));
      return;
    }
    this._bytesWritten += buf.length;
    ArrayPrototypePush(this._chunks, buf);
    callback();
  }

  override _flush(callback: TransformCallback): void {
    const combined = Buffer.concat(this._chunks);
    this._chunks = [];
    const input = toBytes(combined);
    hostProcessAsync(this._mode, input, this._level).then(
      ([code, message, outBytes]) => {
        process.nextTick(() => {
          if (code !== 0) {
            callback(makeZlibError(code, message));
            return;
          }
          if (outBytes.length > this._maxOutputLength) {
            callback(new ERR_BUFFER_TOO_LARGE(this._maxOutputLength));
            return;
          }
          if (outBytes.length > 0) {
            this.push(fromBytes(outBytes));
          }
          callback();
        });
      },
      (err: unknown) => {
        process.nextTick(() => {
          callback(err instanceof Error ? err : new Error(String(err)));
        });
      },
    );
  }

  flush(kind?: number | (() => void), callback?: () => void): void {
    let cb: (() => void) | undefined;
    if (typeof kind === 'function') {
      cb = kind;
    } else {
      cb = callback;
    }
    if (cb !== undefined) {
      process.nextTick(cb);
    }
  }

  params(level: number, strategy: number, callback: (err?: Error | null) => void): void {
    validateNumberRange(level, 'level', constants.Z_MIN_LEVEL, constants.Z_MAX_LEVEL);
    validateNumberRange(strategy, 'strategy', 0, 4);
    this._level = level;
    if (typeof callback === 'function') {
      process.nextTick(callback, null);
    }
  }

  reset(): void {
    this._chunks = [];
    this._bytesWritten = 0;
  }

  close(callback?: () => void): void {
    if (!this._closed) {
      this._closed = true;
      this.destroy();
    }
    if (typeof callback === 'function') {
      process.nextTick(callback);
    }
  }
}

export interface ZlibSubConstructor {
  new (opts?: ZlibOptions): ZlibBase;
  (opts?: ZlibOptions): ZlibBase;
  readonly prototype: ZlibBase;
}

function makeZlibConstructor(mode: number): ZlibSubConstructor {
  const Ctor: ZlibSubConstructor = function (this: ZlibBase | undefined, opts?: ZlibOptions): ZlibBase {
    if (!(this instanceof Ctor)) {
      return new Ctor(opts);
    }
    const validated = validateOptions(opts, mode);
    const streamOpts: TransformOptions | undefined =
      opts && typeof opts === 'object' ? { ...opts, flush: undefined } : undefined;
    Transform.call(this, streamOpts);
    this._mode = mode;
    this._level = validated.level;
    this._maxOutputLength = validated.maxOutputLength;
    this._chunks = [];
    this._bytesWritten = 0;
    this._closed = false;
    this._handle = {};
    return this;
  } as ZlibSubConstructor;
  ObjectSetPrototypeOf(Ctor.prototype, ZlibBase.prototype);
  ObjectSetPrototypeOf(Ctor, ZlibBase);
  return Ctor;
}

export const Deflate: ZlibSubConstructor = makeZlibConstructor(constants.DEFLATE);
export const Inflate: ZlibSubConstructor = makeZlibConstructor(constants.INFLATE);
export const Gzip: ZlibSubConstructor = makeZlibConstructor(constants.GZIP);
export const Gunzip: ZlibSubConstructor = makeZlibConstructor(constants.GUNZIP);
export const DeflateRaw: ZlibSubConstructor = makeZlibConstructor(constants.DEFLATERAW);
export const InflateRaw: ZlibSubConstructor = makeZlibConstructor(constants.INFLATERAW);
export const Unzip: ZlibSubConstructor = makeZlibConstructor(constants.UNZIP);

export function createDeflate(opts?: ZlibOptions): ZlibBase {
  return new Deflate(opts);
}

export function createInflate(opts?: ZlibOptions): ZlibBase {
  return new Inflate(opts);
}

export function createGzip(opts?: ZlibOptions): ZlibBase {
  return new Gzip(opts);
}

export function createGunzip(opts?: ZlibOptions): ZlibBase {
  return new Gunzip(opts);
}

export function createDeflateRaw(opts?: ZlibOptions): ZlibBase {
  return new DeflateRaw(opts);
}

export function createInflateRaw(opts?: ZlibOptions): ZlibBase {
  return new InflateRaw(opts);
}

export function createUnzip(opts?: ZlibOptions): ZlibBase {
  return new Unzip(opts);
}

function createEngineForMode(mode: number, opts?: ZlibOptions): ZlibBase {
  switch (mode) {
    case constants.DEFLATE: return new Deflate(opts);
    case constants.INFLATE: return new Inflate(opts);
    case constants.GZIP: return new Gzip(opts);
    case constants.GUNZIP: return new Gunzip(opts);
    case constants.DEFLATERAW: return new DeflateRaw(opts);
    case constants.INFLATERAW: return new InflateRaw(opts);
    default: return new Unzip(opts);
  }
}

function zlibBufferSync(
  mode: number,
  input: InputType,
  opts?: ZlibOptions,
): Buffer | { buffer: Buffer; engine: ZlibBase } {
  const { level, maxOutputLength, info } = validateOptions(opts, mode);
  const bytes = toBytes(input);
  const [code, message, outBytes] = hostProcess(mode, bytes, level);
  if (code !== 0) {
    throw makeZlibError(code, message);
  }
  if (outBytes.length > maxOutputLength) {
    throw new ERR_BUFFER_TOO_LARGE(maxOutputLength);
  }
  const buffer = fromBytes(outBytes);
  if (info) {
    const engine = createEngineForMode(mode, opts);
    engine._bytesWritten = bytes.length;
    return { buffer, engine };
  }
  return buffer;
}

function zlibBufferAsync(
  mode: number,
  input: InputType,
  optsOrCb: ZlibOptions | CompressCallback,
  maybeCb?: CompressCallback,
): void {
  let opts: ZlibOptions | undefined;
  let callback: CompressCallback;
  if (typeof optsOrCb === 'function') {
    callback = optsOrCb;
  } else {
    opts = optsOrCb;
    if (typeof maybeCb !== 'function') {
      throw new ERR_INVALID_ARG_TYPE('callback', 'Function', maybeCb);
    }
    callback = maybeCb;
  }

  const { level, maxOutputLength, info } = validateOptions(opts, mode);
  const bytes = toBytes(input);
  hostProcessAsync(mode, bytes, level).then(
    ([code, message, outBytes]) => {
      process.nextTick(() => {
        if (code !== 0) {
          callback(makeZlibError(code, message));
          return;
        }
        if (outBytes.length > maxOutputLength) {
          callback(new ERR_BUFFER_TOO_LARGE(maxOutputLength));
          return;
        }
        const buffer = fromBytes(outBytes);
        if (info) {
          const engine = createEngineForMode(mode, opts);
          engine._bytesWritten = bytes.length;
          callback(null, { buffer, engine });
        } else {
          callback(null, buffer);
        }
      });
    },
    (err: unknown) => {
      process.nextTick(() => {
        callback(err instanceof Error ? err : new Error(String(err)));
      });
    },
  );
}

export function deflateSync(buf: InputType, opts?: ZlibOptions): Buffer | { buffer: Buffer; engine: ZlibBase } {
  return zlibBufferSync(constants.DEFLATE, buf, opts);
}

export function inflateSync(buf: InputType, opts?: ZlibOptions): Buffer | { buffer: Buffer; engine: ZlibBase } {
  return zlibBufferSync(constants.INFLATE, buf, opts);
}

export function gzipSync(buf: InputType, opts?: ZlibOptions): Buffer | { buffer: Buffer; engine: ZlibBase } {
  return zlibBufferSync(constants.GZIP, buf, opts);
}

export function gunzipSync(buf: InputType, opts?: ZlibOptions): Buffer | { buffer: Buffer; engine: ZlibBase } {
  return zlibBufferSync(constants.GUNZIP, buf, opts);
}

export function deflateRawSync(buf: InputType, opts?: ZlibOptions): Buffer | { buffer: Buffer; engine: ZlibBase } {
  return zlibBufferSync(constants.DEFLATERAW, buf, opts);
}

export function inflateRawSync(buf: InputType, opts?: ZlibOptions): Buffer | { buffer: Buffer; engine: ZlibBase } {
  return zlibBufferSync(constants.INFLATERAW, buf, opts);
}

export function unzipSync(buf: InputType, opts?: ZlibOptions): Buffer | { buffer: Buffer; engine: ZlibBase } {
  return zlibBufferSync(constants.UNZIP, buf, opts);
}

export function deflate(buf: InputType, optsOrCb: ZlibOptions | CompressCallback, cb?: CompressCallback): void {
  zlibBufferAsync(constants.DEFLATE, buf, optsOrCb, cb);
}

export function inflate(buf: InputType, optsOrCb: ZlibOptions | CompressCallback, cb?: CompressCallback): void {
  zlibBufferAsync(constants.INFLATE, buf, optsOrCb, cb);
}

export function gzip(buf: InputType, optsOrCb: ZlibOptions | CompressCallback, cb?: CompressCallback): void {
  zlibBufferAsync(constants.GZIP, buf, optsOrCb, cb);
}

export function gunzip(buf: InputType, optsOrCb: ZlibOptions | CompressCallback, cb?: CompressCallback): void {
  zlibBufferAsync(constants.GUNZIP, buf, optsOrCb, cb);
}

export function deflateRaw(buf: InputType, optsOrCb: ZlibOptions | CompressCallback, cb?: CompressCallback): void {
  zlibBufferAsync(constants.DEFLATERAW, buf, optsOrCb, cb);
}

export function inflateRaw(buf: InputType, optsOrCb: ZlibOptions | CompressCallback, cb?: CompressCallback): void {
  zlibBufferAsync(constants.INFLATERAW, buf, optsOrCb, cb);
}

export function unzip(buf: InputType, optsOrCb: ZlibOptions | CompressCallback, cb?: CompressCallback): void {
  zlibBufferAsync(constants.UNZIP, buf, optsOrCb, cb);
}

export function crc32(data: string | ArrayBufferView, value = 0): number {
  if (typeof data !== 'string' && !isArrayBufferView(data)) {
    throw new ERR_INVALID_ARG_TYPE('data', ['string', 'Buffer', 'TypedArray', 'DataView'], data);
  }
  if (typeof value !== 'number') {
    throw new ERR_INVALID_ARG_TYPE('value', 'number', value);
  }
  if (!NumberIsInteger(value) || value < 0 || value > 0xffff_ffff) {
    throw new ERR_OUT_OF_RANGE('value', '>= 0 and <= 4294967295', value);
  }
  const bytes = toBytes(data, 'data');
  return hostCrc32(bytes, value) >>> 0;
}

export default {
  Deflate,
  Inflate,
  Gzip,
  Gunzip,
  DeflateRaw,
  InflateRaw,
  Unzip,
  createDeflate,
  createInflate,
  createGzip,
  createGunzip,
  createDeflateRaw,
  createInflateRaw,
  createUnzip,
  deflate,
  deflateSync,
  inflate,
  inflateSync,
  gzip,
  gzipSync,
  gunzip,
  gunzipSync,
  deflateRaw,
  deflateRawSync,
  inflateRaw,
  inflateRawSync,
  unzip,
  unzipSync,
  crc32,
  codes,
  constants,
  Z_NO_FLUSH,
  Z_PARTIAL_FLUSH,
  Z_SYNC_FLUSH,
  Z_FULL_FLUSH,
  Z_FINISH,
  Z_BLOCK,
  Z_TREES,
  Z_OK,
  Z_STREAM_END,
  Z_NEED_DICT,
  Z_ERRNO,
  Z_STREAM_ERROR,
  Z_DATA_ERROR,
  Z_MEM_ERROR,
  Z_BUF_ERROR,
  Z_VERSION_ERROR,
  Z_NO_COMPRESSION,
  Z_BEST_SPEED,
  Z_BEST_COMPRESSION,
  Z_DEFAULT_COMPRESSION,
  Z_FILTERED,
  Z_HUFFMAN_ONLY,
  Z_RLE,
  Z_FIXED,
  Z_DEFAULT_STRATEGY,
  Z_DEFAULT_WINDOWBITS,
  Z_MIN_WINDOWBITS,
  Z_MAX_WINDOWBITS,
  Z_DEFAULT_CHUNK,
  Z_MIN_CHUNK,
  Z_MAX_CHUNK,
  Z_DEFAULT_MEMLEVEL,
  Z_MIN_MEMLEVEL,
  Z_MAX_MEMLEVEL,
  Z_MIN_LEVEL,
  Z_MAX_LEVEL,
  Z_DEFAULT_LEVEL,
  DEFLATE,
  INFLATE,
  GZIP,
  GUNZIP,
  DEFLATERAW,
  INFLATERAW,
  UNZIP,
};
