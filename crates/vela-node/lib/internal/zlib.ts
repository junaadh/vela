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
  ObjectDefineProperty,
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
  BROTLI_ENCODE: 8,
  BROTLI_DECODE: 9,
  ZSTD_COMPRESS: 10,
  ZSTD_DECOMPRESS: 11,

  BROTLI_OPERATION_PROCESS: 0,
  BROTLI_OPERATION_FLUSH: 1,
  BROTLI_OPERATION_FINISH: 2,
  BROTLI_OPERATION_EMIT_METADATA: 3,
  BROTLI_PARAM_MODE: 0,
  BROTLI_MODE_GENERIC: 0,
  BROTLI_MODE_TEXT: 1,
  BROTLI_MODE_FONT: 2,
  BROTLI_DEFAULT_MODE: 0,
  BROTLI_PARAM_QUALITY: 1,
  BROTLI_MIN_QUALITY: 0,
  BROTLI_MAX_QUALITY: 11,
  BROTLI_DEFAULT_QUALITY: 11,
  BROTLI_PARAM_LGWIN: 2,
  BROTLI_MIN_WINDOW_BITS: 10,
  BROTLI_MAX_WINDOW_BITS: 24,
  BROTLI_LARGE_MAX_WINDOW_BITS: 30,
  BROTLI_DEFAULT_WINDOW: 22,
  BROTLI_PARAM_LGBLOCK: 3,
  BROTLI_MIN_INPUT_BLOCK_BITS: 16,
  BROTLI_MAX_INPUT_BLOCK_BITS: 24,
  BROTLI_PARAM_DISABLE_LITERAL_CONTEXT_MODELING: 4,
  BROTLI_PARAM_SIZE_HINT: 5,
  BROTLI_PARAM_LARGE_WINDOW: 6,
  BROTLI_PARAM_NPOSTFIX: 7,
  BROTLI_PARAM_NDIRECT: 8,
  BROTLI_DECODER_PARAM_DISABLE_RING_BUFFER_REALLOCATION: 0,
  BROTLI_DECODER_PARAM_LARGE_WINDOW: 1,

  ZSTD_e_continue: 0,
  ZSTD_e_flush: 1,
  ZSTD_e_end: 2,
  ZSTD_fast: 1,
  ZSTD_dfast: 2,
  ZSTD_greedy: 3,
  ZSTD_lazy: 4,
  ZSTD_lazy2: 5,
  ZSTD_btlazy2: 6,
  ZSTD_btopt: 7,
  ZSTD_btultra: 8,
  ZSTD_btultra2: 9,
  ZSTD_c_compressionLevel: 100,
  ZSTD_c_windowLog: 101,
  ZSTD_c_hashLog: 102,
  ZSTD_c_chainLog: 103,
  ZSTD_c_searchLog: 104,
  ZSTD_c_minMatch: 105,
  ZSTD_c_targetLength: 106,
  ZSTD_c_strategy: 107,
  ZSTD_c_enableLongDistanceMatching: 160,
  ZSTD_c_ldmHashLog: 161,
  ZSTD_c_ldmMinMatch: 162,
  ZSTD_c_ldmBucketSizeLog: 163,
  ZSTD_c_ldmHashRateLog: 164,
  ZSTD_c_contentSizeFlag: 200,
  ZSTD_c_checksumFlag: 201,
  ZSTD_c_dictIDFlag: 202,
  ZSTD_c_nbWorkers: 400,
  ZSTD_c_jobSize: 401,
  ZSTD_c_overlapLog: 402,
  ZSTD_d_windowLogMax: 100,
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
  params?: Record<number, number>;
  pledgedSrcSize?: number;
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

  const isBrotli = mode === constants.BROTLI_ENCODE || mode === constants.BROTLI_DECODE;
  const isZstd = mode === constants.ZSTD_COMPRESS || mode === constants.ZSTD_DECOMPRESS;
  if (isBrotli) {
    level = constants.BROTLI_DEFAULT_QUALITY;
  } else if (isZstd) {
    level = 3;
  }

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
  if (opts.params !== undefined) {
    if (opts.params === null || typeof opts.params !== 'object') {
      throw new ERR_INVALID_ARG_TYPE('options.params', 'Object', opts.params);
    }
    if (isBrotli && opts.params[constants.BROTLI_PARAM_QUALITY] !== undefined) {
      level = validateNumberRange(
        opts.params[constants.BROTLI_PARAM_QUALITY],
        'options.params[BROTLI_PARAM_QUALITY]',
        constants.BROTLI_MIN_QUALITY,
        constants.BROTLI_MAX_QUALITY,
      );
    } else if (isZstd && opts.params[constants.ZSTD_c_compressionLevel] !== undefined) {
      level = validateNumberRange(
        opts.params[constants.ZSTD_c_compressionLevel],
        'options.params[ZSTD_c_compressionLevel]',
        -131072,
        22,
      );
    }
  }
  if (!isBrotli && !isZstd && opts.windowBits !== undefined) {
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
    if (isBrotli) {
      validateNumberRange(opts.flush, 'options.flush', constants.BROTLI_OPERATION_PROCESS, constants.BROTLI_OPERATION_EMIT_METADATA);
    } else if (isZstd) {
      validateNumberRange(opts.flush, 'options.flush', constants.ZSTD_e_continue, constants.ZSTD_e_end);
    } else {
      validateNumberRange(opts.flush, 'options.flush', constants.Z_NO_FLUSH, constants.Z_TREES);
    }
  }
  if (opts.finishFlush !== undefined) {
    if (isBrotli) {
      validateNumberRange(opts.finishFlush, 'options.finishFlush', constants.BROTLI_OPERATION_PROCESS, constants.BROTLI_OPERATION_EMIT_METADATA);
    } else if (isZstd) {
      validateNumberRange(opts.finishFlush, 'options.finishFlush', constants.ZSTD_e_continue, constants.ZSTD_e_end);
    } else {
      validateNumberRange(
        opts.finishFlush,
        'options.finishFlush',
        constants.Z_NO_FLUSH,
        constants.Z_TREES,
      );
    }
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

function toBytes(input: unknown, name = 'buffer'): Uint8Array {
  if (typeof input === 'string') {
    return Buffer.from(input);
  }
  if (isArrayBufferView(input)) {
    return new Uint8Array(input.buffer, input.byteOffset, input.byteLength);
  }
  if (isAnyArrayBuffer(input)) {
    return new Uint8Array(input);
  }
  throw new ERR_INVALID_ARG_TYPE(
    name,
    ['string', 'Buffer', 'TypedArray', 'DataView', 'ArrayBuffer'],
    input,
  );
}

function fromBytes(bytes: Uint8Array): Buffer {
  return Buffer.from(bytes.buffer, bytes.byteOffset, bytes.byteLength);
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
    const [code, message, outBytes] = hostProcess(this._mode, bytes, this._level, this._maxOutputLength);
    if (code === -7) {
      throw new ERR_BUFFER_TOO_LARGE(this._maxOutputLength);
    }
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
    hostProcessAsync(this._mode, input, this._level, this._maxOutputLength).then(
      ([code, message, outBytes]) => {
        process.nextTick(() => {
          if (code === -7) {
            callback(new ERR_BUFFER_TOO_LARGE(this._maxOutputLength));
            return;
          }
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
      if (kind !== undefined) {
        if (this._mode === constants.BROTLI_ENCODE || this._mode === constants.BROTLI_DECODE) {
          validateNumberRange(kind, 'kind', constants.BROTLI_OPERATION_PROCESS, constants.BROTLI_OPERATION_EMIT_METADATA);
        } else if (this._mode === constants.ZSTD_COMPRESS || this._mode === constants.ZSTD_DECOMPRESS) {
          validateNumberRange(kind, 'kind', constants.ZSTD_e_continue, constants.ZSTD_e_end);
        } else {
          validateNumberRange(kind, 'kind', constants.Z_NO_FLUSH, constants.Z_TREES);
        }
      }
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

let instantiationWarned = false;

function makeZlibConstructor(mode: number, name: string): ZlibSubConstructor {
  const Ctor: ZlibSubConstructor = function (this: ZlibBase | undefined, opts?: ZlibOptions): ZlibBase {
    if (!(this instanceof Ctor)) {
      if (!instantiationWarned) {
        instantiationWarned = true;
        process.emitWarning(
          `Instantiating ${name} without the 'new' keyword has been deprecated.`,
          'DeprecationWarning',
          'DEP0184',
        );
      }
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
  ObjectDefineProperty(Ctor, 'name', { __proto__: null, value: name, configurable: true });
  return Ctor;
}

export const Deflate: ZlibSubConstructor = makeZlibConstructor(constants.DEFLATE, 'Deflate');
export const Inflate: ZlibSubConstructor = makeZlibConstructor(constants.INFLATE, 'Inflate');
export const Gzip: ZlibSubConstructor = makeZlibConstructor(constants.GZIP, 'Gzip');
export const Gunzip: ZlibSubConstructor = makeZlibConstructor(constants.GUNZIP, 'Gunzip');
export const DeflateRaw: ZlibSubConstructor = makeZlibConstructor(constants.DEFLATERAW, 'DeflateRaw');
export const InflateRaw: ZlibSubConstructor = makeZlibConstructor(constants.INFLATERAW, 'InflateRaw');
export const Unzip: ZlibSubConstructor = makeZlibConstructor(constants.UNZIP, 'Unzip');
export const BrotliCompress: ZlibSubConstructor = makeZlibConstructor(constants.BROTLI_ENCODE, 'BrotliCompress');
export const BrotliDecompress: ZlibSubConstructor = makeZlibConstructor(constants.BROTLI_DECODE, 'BrotliDecompress');
export const ZstdCompress: ZlibSubConstructor = makeZlibConstructor(constants.ZSTD_COMPRESS, 'ZstdCompress');
export const ZstdDecompress: ZlibSubConstructor = makeZlibConstructor(constants.ZSTD_DECOMPRESS, 'ZstdDecompress');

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

export function createBrotliCompress(opts?: ZlibOptions): ZlibBase {
  return new BrotliCompress(opts);
}

export function createBrotliDecompress(opts?: ZlibOptions): ZlibBase {
  return new BrotliDecompress(opts);
}

export function createZstdCompress(opts?: ZlibOptions): ZlibBase {
  return new ZstdCompress(opts);
}

export function createZstdDecompress(opts?: ZlibOptions): ZlibBase {
  return new ZstdDecompress(opts);
}

function createEngineForMode(mode: number, opts?: ZlibOptions): ZlibBase {
  switch (mode) {
    case constants.DEFLATE: return new Deflate(opts);
    case constants.INFLATE: return new Inflate(opts);
    case constants.GZIP: return new Gzip(opts);
    case constants.GUNZIP: return new Gunzip(opts);
    case constants.DEFLATERAW: return new DeflateRaw(opts);
    case constants.INFLATERAW: return new InflateRaw(opts);
    case constants.BROTLI_ENCODE: return new BrotliCompress(opts);
    case constants.BROTLI_DECODE: return new BrotliDecompress(opts);
    case constants.ZSTD_COMPRESS: return new ZstdCompress(opts);
    case constants.ZSTD_DECOMPRESS: return new ZstdDecompress(opts);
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
  const [code, message, outBytes] = hostProcess(mode, bytes, level, maxOutputLength);
  if (code === -7) {
    throw new ERR_BUFFER_TOO_LARGE(maxOutputLength);
  }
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
  hostProcessAsync(mode, bytes, level, maxOutputLength).then(
    ([code, message, outBytes]) => {
      process.nextTick(() => {
        if (code === -7) {
          callback(new ERR_BUFFER_TOO_LARGE(maxOutputLength));
          return;
        }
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

export function brotliCompressSync(buf: InputType, opts?: ZlibOptions): Buffer | { buffer: Buffer; engine: ZlibBase } {
  return zlibBufferSync(constants.BROTLI_ENCODE, buf, opts);
}

export function brotliDecompressSync(buf: InputType, opts?: ZlibOptions): Buffer | { buffer: Buffer; engine: ZlibBase } {
  return zlibBufferSync(constants.BROTLI_DECODE, buf, opts);
}

export function zstdCompressSync(buf: InputType, opts?: ZlibOptions): Buffer | { buffer: Buffer; engine: ZlibBase } {
  return zlibBufferSync(constants.ZSTD_COMPRESS, buf, opts);
}

export function zstdDecompressSync(buf: InputType, opts?: ZlibOptions): Buffer | { buffer: Buffer; engine: ZlibBase } {
  return zlibBufferSync(constants.ZSTD_DECOMPRESS, buf, opts);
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

export function brotliCompress(buf: InputType, optsOrCb: ZlibOptions | CompressCallback, cb?: CompressCallback): void {
  zlibBufferAsync(constants.BROTLI_ENCODE, buf, optsOrCb, cb);
}

export function brotliDecompress(buf: InputType, optsOrCb: ZlibOptions | CompressCallback, cb?: CompressCallback): void {
  zlibBufferAsync(constants.BROTLI_DECODE, buf, optsOrCb, cb);
}

export function zstdCompress(buf: InputType, optsOrCb: ZlibOptions | CompressCallback, cb?: CompressCallback): void {
  zlibBufferAsync(constants.ZSTD_COMPRESS, buf, optsOrCb, cb);
}

export function zstdDecompress(buf: InputType, optsOrCb: ZlibOptions | CompressCallback, cb?: CompressCallback): void {
  zlibBufferAsync(constants.ZSTD_DECOMPRESS, buf, optsOrCb, cb);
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

const zlibExport = {
  Deflate,
  Inflate,
  Gzip,
  Gunzip,
  DeflateRaw,
  InflateRaw,
  Unzip,
  BrotliCompress,
  BrotliDecompress,
  ZstdCompress,
  ZstdDecompress,
  createDeflate,
  createInflate,
  createGzip,
  createGunzip,
  createDeflateRaw,
  createInflateRaw,
  createUnzip,
  createBrotliCompress,
  createBrotliDecompress,
  createZstdCompress,
  createZstdDecompress,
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
  brotliCompress,
  brotliCompressSync,
  brotliDecompress,
  brotliDecompressSync,
  zstdCompress,
  zstdCompressSync,
  zstdDecompress,
  zstdDecompressSync,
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

ObjectDefineProperty(zlibExport, 'codes', {
  __proto__: null,
  value: codes,
  writable: false,
  enumerable: true,
  configurable: false,
});

export default zlibExport;
export { zlibExport as 'module.exports' };
