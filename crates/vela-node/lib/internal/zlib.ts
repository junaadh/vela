// Ported from Node.js v26.12.1's undici, lib/zlib.js (MIT: see crates/vela-node/LICENSE). The code is Node's; the ZIP archive API (experimental)
// is not here yet. What node_zlib.cc does is in `CompressionStream` and `src/zlib.rs`.


import { Buffer } from 'node:buffer';
import assert from 'node:internal/assert';
import asyncHooks from 'node:internal/async_hooks';
import { FastBuffer } from 'node:internal/buffer';
import { codes as errorCodes, genericNodeError } from 'node:internal/errors';
import type { TransformCallback, TransformOptions, Transform as TransformInstance } from 'node:internal/streams/transform';
import { assignFunctionName, deprecateInstantiation } from 'node:internal/util';
import { isAnyArrayBuffer, isArrayBufferView, isUint8Array } from 'node:internal/util/types';
import {
  checkRangesOrGetDefault,
  validateBoolean,
  validateFiniteNumber,
  validateFunction,
  validateUint32,
} from 'node:internal/validators';
import { Transform, finished } from 'node:stream';
import { nativeError } from 'vela:node/buffer_binding';
import * as host from 'vela:node/zlib';
import type { Written } from 'vela:node/zlib';

const {
  ArrayBuffer,
  ArrayPrototypePush,
  Error,
  FunctionPrototypeBind,
  FunctionPrototypeCall,
  MathMax,
  NumberIsNaN,
  NumberIsSafeInteger,
  NumberPOSITIVE_INFINITY,
  TypedArrayPrototypeGetByteLength,
  ObjectDefineProperties,
  ObjectDefineProperty,
  ObjectEntries,
  ObjectFreeze,
  ObjectGetOwnPropertyDescriptors,
  ObjectKeys,
  ObjectSetPrototypeOf,
  PromisePrototypeThen,
  StringPrototypeStartsWith,
  RangeError,
  Symbol,
  TypeError,
  TypedArrayPrototypeFill,
  TypedArrayPrototypeSet,
  TypedArrayPrototypeSubarray,
  Uint32Array,
  Uint8Array,
} = primordials;

const {
  ERR_BROTLI_INVALID_PARAM,
  ERR_BUFFER_TOO_LARGE,
  ERR_INVALID_ARG_TYPE,
  ERR_OUT_OF_RANGE,
  ERR_TRAILING_JUNK_AFTER_STREAM_END,
  ERR_ZLIB_INITIALIZATION_FAILED,
  ERR_ZSTD_INVALID_PARAM,
} = errorCodes;

const { owner_symbol } = asyncHooks.symbols;

const kFlushFlag: unique symbol = Symbol('kFlushFlag') as typeof kFlushFlag;
const kError: unique symbol = Symbol('kError') as typeof kError;

const constants = ObjectFreeze({
  __proto__: null,
  Z_NO_FLUSH: 0,
  Z_PARTIAL_FLUSH: 1,
  Z_SYNC_FLUSH: 2,
  Z_FULL_FLUSH: 3,
  Z_FINISH: 4,
  Z_BLOCK: 5,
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
  ZLIB_VERNUM: 4800,
  DEFLATE: 1,
  INFLATE: 2,
  GZIP: 3,
  GUNZIP: 4,
  DEFLATERAW: 5,
  INFLATERAW: 6,
  UNZIP: 7,
  BROTLI_DECODE: 8,
  BROTLI_ENCODE: 9,
  ZSTD_DECOMPRESS: 11,
  ZSTD_COMPRESS: 10,
  Z_MIN_WINDOWBITS: 8,
  Z_MAX_WINDOWBITS: 15,
  Z_DEFAULT_WINDOWBITS: 15,
  Z_MIN_CHUNK: 64,
  Z_MAX_CHUNK: NumberPOSITIVE_INFINITY,
  Z_DEFAULT_CHUNK: 16384,
  Z_MIN_MEMLEVEL: 1,
  Z_MAX_MEMLEVEL: 9,
  Z_DEFAULT_MEMLEVEL: 8,
  Z_MIN_LEVEL: -1,
  Z_MAX_LEVEL: 9,
  Z_DEFAULT_LEVEL: -1,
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
  BROTLI_DECODER_RESULT_ERROR: 0,
  BROTLI_DECODER_RESULT_SUCCESS: 1,
  BROTLI_DECODER_RESULT_NEEDS_MORE_INPUT: 2,
  BROTLI_DECODER_RESULT_NEEDS_MORE_OUTPUT: 3,
  BROTLI_DECODER_PARAM_DISABLE_RING_BUFFER_REALLOCATION: 0,
  BROTLI_DECODER_PARAM_LARGE_WINDOW: 1,
  BROTLI_DECODER_NO_ERROR: 0,
  BROTLI_DECODER_SUCCESS: 1,
  BROTLI_DECODER_NEEDS_MORE_INPUT: 2,
  BROTLI_DECODER_NEEDS_MORE_OUTPUT: 3,
  BROTLI_DECODER_ERROR_FORMAT_EXUBERANT_NIBBLE: -1,
  BROTLI_DECODER_ERROR_FORMAT_RESERVED: -2,
  BROTLI_DECODER_ERROR_FORMAT_EXUBERANT_META_NIBBLE: -3,
  BROTLI_DECODER_ERROR_FORMAT_SIMPLE_HUFFMAN_ALPHABET: -4,
  BROTLI_DECODER_ERROR_FORMAT_SIMPLE_HUFFMAN_SAME: -5,
  BROTLI_DECODER_ERROR_FORMAT_CL_SPACE: -6,
  BROTLI_DECODER_ERROR_FORMAT_HUFFMAN_SPACE: -7,
  BROTLI_DECODER_ERROR_FORMAT_CONTEXT_MAP_REPEAT: -8,
  BROTLI_DECODER_ERROR_FORMAT_BLOCK_LENGTH_1: -9,
  BROTLI_DECODER_ERROR_FORMAT_BLOCK_LENGTH_2: -10,
  BROTLI_DECODER_ERROR_FORMAT_TRANSFORM: -11,
  BROTLI_DECODER_ERROR_FORMAT_DICTIONARY: -12,
  BROTLI_DECODER_ERROR_FORMAT_WINDOW_BITS: -13,
  BROTLI_DECODER_ERROR_FORMAT_PADDING_1: -14,
  BROTLI_DECODER_ERROR_FORMAT_PADDING_2: -15,
  BROTLI_DECODER_ERROR_FORMAT_DISTANCE: -16,
  BROTLI_DECODER_ERROR_FORMAT_BLOCK_SWITCH: -17,
  BROTLI_DECODER_ERROR_DICTIONARY_NOT_SET: -19,
  BROTLI_DECODER_ERROR_INVALID_ARGUMENTS: -20,
  BROTLI_DECODER_ERROR_ALLOC_CONTEXT_MODES: -21,
  BROTLI_DECODER_ERROR_ALLOC_TREE_GROUPS: -22,
  BROTLI_DECODER_ERROR_ALLOC_CONTEXT_MAP: -25,
  BROTLI_DECODER_ERROR_ALLOC_RING_BUFFER_1: -26,
  BROTLI_DECODER_ERROR_ALLOC_RING_BUFFER_2: -27,
  BROTLI_DECODER_ERROR_ALLOC_BLOCK_TYPE_TREES: -30,
  BROTLI_DECODER_ERROR_UNREACHABLE: -31,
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
  ZSTD_CLEVEL_DEFAULT: 3,
  ZSTD_error_no_error: 0,
  ZSTD_error_GENERIC: 1,
  ZSTD_error_prefix_unknown: 10,
  ZSTD_error_version_unsupported: 12,
  ZSTD_error_frameParameter_unsupported: 14,
  ZSTD_error_frameParameter_windowTooLarge: 16,
  ZSTD_error_corruption_detected: 20,
  ZSTD_error_checksum_wrong: 22,
  ZSTD_error_literals_headerWrong: 24,
  ZSTD_error_dictionary_corrupted: 30,
  ZSTD_error_dictionary_wrong: 32,
  ZSTD_error_dictionaryCreation_failed: 34,
  ZSTD_error_parameter_unsupported: 40,
  ZSTD_error_parameter_combination_unsupported: 41,
  ZSTD_error_parameter_outOfBound: 42,
  ZSTD_error_tableLog_tooLarge: 44,
  ZSTD_error_maxSymbolValue_tooLarge: 46,
  ZSTD_error_maxSymbolValue_tooSmall: 48,
  ZSTD_error_stabilityCondition_notRespected: 50,
  ZSTD_error_stage_wrong: 60,
  ZSTD_error_init_missing: 62,
  ZSTD_error_memory_allocation: 64,
  ZSTD_error_workSpace_tooSmall: 66,
  ZSTD_error_dstSize_tooSmall: 70,
  ZSTD_error_srcSize_wrong: 72,
  ZSTD_error_dstBuffer_null: 74,
  ZSTD_error_noForwardProgress_destFull: 80,
  ZSTD_error_noForwardProgress_inputEmpty: 82,
});

type Constants = typeof constants;
type CodeName = 'Z_OK' | 'Z_STREAM_END' | 'Z_NEED_DICT' | 'Z_ERRNO' | 'Z_STREAM_ERROR' | 'Z_DATA_ERROR' |
  'Z_MEM_ERROR' | 'Z_BUF_ERROR' | 'Z_VERSION_ERROR';

export type InputType = string | ArrayBufferView | ArrayBufferLike;

export interface ZlibOptions extends Omit<TransformOptions, 'flush'> {
  flush?: number;
  finishFlush?: number;
  chunkSize?: number;
  windowBits?: number;
  level?: number;
  memLevel?: number;
  strategy?: number;
  dictionary?: ArrayBufferView | ArrayBufferLike;
  info?: boolean;
  maxOutputLength?: number;
  rejectGarbageAfterEnd?: boolean;
  params?: Record<string, number | boolean>;
  pledgedSrcSize?: number;
}

/** What a convenience method gives with `info: true`. */
export interface BufferAndEngine {
  buffer: Buffer;
  engine: ZlibBase;
}

export type CompressCallback = (error: Error | null, result?: Buffer | BufferAndEngine) => void;

/** A chunk; those of `flush()` are empty and say how to flush. */
type Chunk = Uint8Array & { [kFlushFlag]?: number };

interface FlushFlags {
  flush: number;
  finishFlush: number;
  fullFlush: number;
}

const {
  // Zlib flush levels
  Z_NO_FLUSH, Z_BLOCK, Z_PARTIAL_FLUSH, Z_SYNC_FLUSH, Z_FULL_FLUSH, Z_FINISH,
  // Zlib option values
  Z_MIN_CHUNK, Z_MIN_WINDOWBITS, Z_MAX_WINDOWBITS, Z_MIN_LEVEL, Z_MAX_LEVEL,
  Z_MIN_MEMLEVEL, Z_MAX_MEMLEVEL, Z_DEFAULT_CHUNK, Z_DEFAULT_COMPRESSION,
  Z_DEFAULT_STRATEGY, Z_DEFAULT_WINDOWBITS, Z_DEFAULT_MEMLEVEL, Z_FIXED,
  // Node's compression stream modes (node_zlib_mode)
  DEFLATE, DEFLATERAW, INFLATE, INFLATERAW, GZIP, GUNZIP, UNZIP,
  BROTLI_DECODE, BROTLI_ENCODE,
  ZSTD_COMPRESS, ZSTD_DECOMPRESS,
  // Brotli operations (~flush levels)
  BROTLI_OPERATION_PROCESS, BROTLI_OPERATION_FLUSH,
  BROTLI_OPERATION_FINISH, BROTLI_OPERATION_EMIT_METADATA,
  // Zstd end directives (~flush levels)
  ZSTD_e_continue, ZSTD_e_flush, ZSTD_e_end,
} = constants;

// Translation table for return codes.
const codes: Record<string | number, string | number> = {};
for (const name of ['Z_OK', 'Z_STREAM_END', 'Z_NEED_DICT', 'Z_ERRNO', 'Z_STREAM_ERROR', 'Z_DATA_ERROR', 'Z_MEM_ERROR',
  'Z_BUF_ERROR', 'Z_VERSION_ERROR'] as CodeName[]) {
  codes[name] = constants[name];
}
for (const name of ObjectKeys(codes)) {
  codes[codes[name]] = name;
}

// Read as this module loads, as Node's zlib reads it: a program may have changed it.
const { kMaxLength } = (require('node:buffer') as { default: { kMaxLength: number } }).default;

/** node_zlib.cc's out-of-bounds write, for a view whose `byteLength` says more than it has. */
function outOfBounds(which: 'input' | 'output'): RangeError {
  const error = new RangeError(`${which} buffer is out of bounds`) as RangeError & { code: string };
  error.code = 'ERR_OUT_OF_RANGE';
  return error;
}

/** node_zlib.cc's `CompressionStream`: the native side of a stream. */
class CompressionStream {
  declare [owner_symbol]: ZlibBase;
  declare onerror: (message: string, errno: number, code: string) => void;
  declare buffer: Uint8Array | null;
  declare cb: TransformCallback;
  declare availOutBefore: number;
  declare availInBefore: number;
  declare inOff: number;
  declare flushFlag: number;
  #id: number;
  #state: Uint32Array;
  #writing = false;
  #closing = false;
  // The chunk the engine still has a part of, and where that begins.
  #held: Uint8Array | null = null;
  #heldFrom = 0;
  // Called after each write that did not fail.
  #processCallback: (handle: CompressionStream) => void;

  constructor(id: number, state: Uint32Array, onwrite: (handle: CompressionStream) => void = processCallback) {
    this.#id = id;
    this.#state = state;
    this.#processCallback = onwrite;
    host.closeWith(id, this);
  }

  write(flush: number, input: Uint8Array, inOff: number, inLen: number, out: Uint8Array, outOff: number, outLen: number): void {
    if (inOff + inLen > TypedArrayPrototypeGetByteLength(input)) throw outOfBounds('input');
    const goesOn = input === this.#held && inOff === this.#heldFrom && inOff + inLen === input.byteLength;
    this.#writing = true;
    this.#held = null;
    PromisePrototypeThen(
      host.write(this.#id, flush, goesOn ? undefined : TypedArrayPrototypeSubarray(input, inOff, inOff + inLen), outLen),
      (written) => process.nextTick(afterWrite, this, written, input, inOff + inLen, out, outOff, outLen),
    );
  }

  writeSync(flush: number, input: Uint8Array, inOff: number, inLen: number, out: Uint8Array, outOff: number, outLen: number): void {
    this.#state[0] = outLen;
    const failure = host.writeSync(this.#id, flush, input, inOff, inLen, out, outOff, this.#state);
    if (failure !== undefined) this.onerror(failure[0], failure[1], failure[2]);
  }

  writeAll(flush: number, input: Uint8Array, limit: number): Written {
    this.#held = null;
    return host.writeAll(this.#id, flush, input, limit);
  }

  static after(
    handle: CompressionStream,
    { 0: left, 1: written, 2: failure }: Written,
    input: Uint8Array,
    inEnd: number,
    out: Uint8Array,
    outOff: number,
    outLen: number,
  ): void {
    handle.#writing = false;
    if (failure !== undefined) {
      handle.onerror(failure[0], failure[1], failure[2]);
    } else {
      if (left > 0 && inEnd === input.byteLength) {
        handle.#held = input;
        handle.#heldFrom = inEnd - left;
      }
      TypedArrayPrototypeSet(out, written, outOff);
      handle.#state[0] = outLen - written.byteLength;
      handle.#state[1] = left;
      handle.#processCallback(handle);
    }
    if (handle.#closing) handle.close();
  }

  params(level: number, strategy: number): void {
    const failure = host.params(this.#id, level, strategy);
    if (failure !== undefined) this.onerror(failure[0], failure[1], failure[2]);
  }

  reset(): void {
    if (this.#writing) throw new Error('Cannot reset zlib stream while a write is in progress');
    this.#held = null;
    const failure = host.reset(this.#id);
    if (failure !== undefined) this.onerror(failure[0], failure[1], failure[2]);
  }

  close(): void {
    this.#closing = this.#writing;
    if (!this.#writing) host.close(this.#id);
  }
}
const afterWrite = CompressionStream.after;

// Their names are in stacks and in what `inspect` shows.
const binding = {
  Zlib: class Zlib extends CompressionStream {},
  BrotliDecoder: class BrotliDecoder extends CompressionStream {},
  BrotliEncoder: class BrotliEncoder extends CompressionStream {},
  ZstdCompress: class ZstdCompress extends CompressionStream {},
  ZstdDecompress: class ZstdDecompress extends CompressionStream {},
};

export interface ZlibBase extends TransformInstance {
  [kError]: Error | null;
  bytesWritten: number;
  _handle: CompressionStream | null;
  _writeState: Uint32Array;
  _outBuffer: Buffer;
  _outOffset: number;
  _chunkSize: number;
  _defaultFlushFlag: number;
  _finishFlushFlag: number;
  _defaultFullFlushFlag: number;
  _flushBoundIdx: number;
  _info: boolean | undefined;
  _maxOutputLength: number;
  _rejectGarbageAfterEnd: boolean;
  readonly _closed: boolean;
  reset(): void;
  flush(kind?: number | (() => void), callback?: () => void): void;
  close(callback?: () => void): void;
  _processChunk(chunk: Uint8Array, flushFlag: number, cb?: TransformCallback): Buffer | void;
  // Of those that work with zlib itself.
  _level: number;
  _strategy: number;
  _mode: number;
  params(level: number, strategy: number, callback: () => void): void;
  // Of those that a convenience method made.
  buffers: Buffer[] | null;
  nread: number;
  cb: CompressCallback;
}

export interface ZlibConstructor {
  new (opts?: ZlibOptions): ZlibBase;
  (opts?: ZlibOptions): ZlibBase;
  readonly prototype: ZlibBase;
}

function zlibBuffer(engine: ZlibBase, buffer: unknown, callback: CompressCallback): void {
  validateFunction(callback, 'callback');
  // Streams do not support non-Uint8Array ArrayBufferViews yet. Convert it to a
  // Buffer without copying.
  if (isArrayBufferView(buffer) && !isUint8Array(buffer)) {
    buffer = Buffer.from(buffer.buffer, buffer.byteOffset, buffer.byteLength);
  } else if (isAnyArrayBuffer(buffer)) {
    buffer = Buffer.from(buffer);
  }
  engine.buffers = null;
  engine.nread = 0;
  engine.cb = callback;
  engine.on('data', zlibBufferOnData);
  engine.on('error', zlibBufferOnError);
  engine.on('end', zlibBufferOnEnd);
  engine.end(buffer);
}

function zlibBufferOnData(this: ZlibBase, chunk: Buffer): void {
  if (!this.buffers) {
    this.buffers = [chunk];
  } else {
    ArrayPrototypePush(this.buffers, chunk);
  }
  this.nread += chunk.length;
  if (this.nread > this._maxOutputLength) {
    this.close();
    this.removeAllListeners('end');
    this.cb(new ERR_BUFFER_TOO_LARGE(this._maxOutputLength));
  }
}

function zlibBufferOnError(this: ZlibBase, err: Error): void {
  this.removeAllListeners('end');
  this.cb(err);
}

function zlibBufferOnEnd(this: ZlibBase): void {
  const { buffers } = this;
  const buf = buffers === null || this.nread === 0 ? new FastBuffer() as Buffer :
    (buffers.length === 1 ? buffers[0] : Buffer.concat(buffers, this.nread));
  this.close();
  if (this._info)
    this.cb(null, { buffer: buf, engine: this });
  else
    this.cb(null, buf);
}

function zlibBufferSync(engine: ZlibBase, buffer: unknown): Buffer | BufferAndEngine {
  let input: Uint8Array;
  if (typeof buffer === 'string') {
    input = Buffer.from(buffer);
  } else if (isUint8Array(buffer)) {
    input = buffer;
  } else if (isArrayBufferView(buffer)) {
    input = new Uint8Array(buffer.buffer, buffer.byteOffset, buffer.byteLength);
  } else if (isAnyArrayBuffer(buffer)) {
    input = Buffer.from(buffer);
  } else {
    throw new ERR_INVALID_ARG_TYPE(
      'buffer',
      ['string', 'Buffer', 'TypedArray', 'DataView', 'ArrayBuffer'],
      buffer,
    );
  }
  const result = processChunkSync(engine, input, engine._finishFlushFlag);
  if (engine._info)
    return { buffer: result, engine };
  return result;
}

function zlibOnError(this: CompressionStream, message: string, errno: number, code: string): void {
  const self = this[owner_symbol];
  // There is no way to cleanly recover.
  // Continuing only obscures problems.

  let error: Error;
  if (code === 'ERR_TRAILING_JUNK_AFTER_STREAM_END') {
    error = new ERR_TRAILING_JUNK_AFTER_STREAM_END();
  } else {
    error = genericNodeError(message, { errno, code });
  }
  self.destroy(error);
  self[kError] = error;
}

const FLUSH_BOUND = [
  [ Z_NO_FLUSH, Z_BLOCK ],
  [ BROTLI_OPERATION_PROCESS, BROTLI_OPERATION_EMIT_METADATA ],
  [ ZSTD_e_continue, ZSTD_e_end ],
];
const FLUSH_BOUND_IDX_NORMAL = 0;
const FLUSH_BOUND_IDX_BROTLI = 1;
const FLUSH_BOUND_IDX_ZSTD = 2;

/** The base class for all Zlib-style streams. */
const ZlibBase = function(
  this: ZlibBase,
  opts: ZlibOptions | undefined,
  mode: number,
  handle: CompressionStream,
  { flush, finishFlush, fullFlush }: FlushFlags,
): void {
  let chunkSize: number = Z_DEFAULT_CHUNK;
  let maxOutputLength: number = kMaxLength;
  // The ZlibBase class is not exported to user land, the mode should only be
  // passed in by us.
  assert(typeof mode === 'number');
  assert(mode >= DEFLATE && mode <= ZSTD_DECOMPRESS);

  let flushBoundIdx: number;
  if (mode === BROTLI_ENCODE || mode === BROTLI_DECODE) {
    flushBoundIdx = FLUSH_BOUND_IDX_BROTLI;
  } else if (mode === ZSTD_COMPRESS || mode === ZSTD_DECOMPRESS) {
    flushBoundIdx = FLUSH_BOUND_IDX_ZSTD;
  } else {
    flushBoundIdx = FLUSH_BOUND_IDX_NORMAL;
  }

  if (opts) {
    if (validateFiniteNumber(opts.chunkSize, 'options.chunkSize')) {
      chunkSize = opts.chunkSize ?? Z_DEFAULT_CHUNK;
      if (chunkSize < Z_MIN_CHUNK) {
        throw new ERR_OUT_OF_RANGE('options.chunkSize',
                                   `>= ${Z_MIN_CHUNK}`, chunkSize);
      }
    }

    flush = checkRangesOrGetDefault(
      opts.flush, 'options.flush',
      FLUSH_BOUND[flushBoundIdx][0], FLUSH_BOUND[flushBoundIdx][1], flush);

    finishFlush = checkRangesOrGetDefault(
      opts.finishFlush, 'options.finishFlush',
      FLUSH_BOUND[flushBoundIdx][0], FLUSH_BOUND[flushBoundIdx][1],
      finishFlush);

    maxOutputLength = checkRangesOrGetDefault(
      opts.maxOutputLength, 'options.maxOutputLength',
      1, kMaxLength, kMaxLength);

    if (opts.rejectGarbageAfterEnd !== undefined) {
      validateBoolean(
        opts.rejectGarbageAfterEnd,
        'options.rejectGarbageAfterEnd',
      );
    }

    if (opts.encoding || opts.objectMode || opts.writableObjectMode ||
          opts.decodeStrings === false) {
      opts = { ...opts };
      opts.encoding = null;
      opts.objectMode = false;
      opts.writableObjectMode = false;
      opts.decodeStrings = true;
    }
  }

  FunctionPrototypeCall(Transform, this, { autoDestroy: true, ...opts, flush: undefined });
  this[kError] = null;
  this.bytesWritten = 0;
  this._handle = handle;
  handle[owner_symbol] = this;
  // Used by processCallback() and zlibOnError()
  handle.onerror = zlibOnError;
  this._outBuffer = Buffer.allocUnsafe(chunkSize);
  this._outOffset = 0;

  this._chunkSize = chunkSize;
  this._defaultFlushFlag = flush;
  this._finishFlushFlag = finishFlush;
  this._defaultFullFlushFlag = fullFlush;
  this._flushBoundIdx = flushBoundIdx;
  this._info = opts?.info;
  this._maxOutputLength = maxOutputLength;

  this._rejectGarbageAfterEnd = opts?.rejectGarbageAfterEnd === true;
} as Function as { prototype: ZlibBase } & Function;
ObjectSetPrototypeOf(ZlibBase.prototype, Transform.prototype);
ObjectSetPrototypeOf(ZlibBase, Transform);
ObjectDefineProperty(ZlibBase.prototype, '_closed', {
  __proto__: null,
  configurable: true,
  enumerable: true,
  get(this: ZlibBase) {
    return !this._handle;
  },
});

ZlibBase.prototype.reset = function(this: ZlibBase): void {
  const { _handle: handle } = this;
  assert(handle, 'zlib binding closed');
  return handle.reset();
};

/**
 * This is the _flush function called by the transform class,
 * internally, when the last chunk has been written.
 */
ZlibBase.prototype._flush = function(this: ZlibBase, callback: TransformCallback): void {
  this._transform(new FastBuffer(), '', callback);
};

/**
 * Force Transform compat behavior.
 */
ZlibBase.prototype._final = function(callback?: () => void): void {
  callback?.();
};

// If a flush is scheduled while another flush is still pending, a way to figure
// out which one is the "stronger" flush is needed.
// This is currently only used to figure out which flush flag to use for the
// last chunk.
// Roughly, the following holds:
// Z_NO_FLUSH < Z_BLOCK < Z_PARTIAL_FLUSH <
//     Z_SYNC_FLUSH < Z_FULL_FLUSH < Z_FINISH
const flushiness: number[] = [];
const kFlushFlagList: number[] = [Z_NO_FLUSH, Z_BLOCK, Z_PARTIAL_FLUSH,
                        Z_SYNC_FLUSH, Z_FULL_FLUSH, Z_FINISH];
for (let i = 0; i < kFlushFlagList.length; i++) {
  flushiness[kFlushFlagList[i]] = i;
}

function maxFlush(a: number, b: number): number {
  return flushiness[a] > flushiness[b] ? a : b;
}

// Set up a list of 'special' buffers that can be written using .write()
// from the .flush() code as a way of introducing flushing operations into the
// write sequence.
const kFlushBuffers: Chunk[] = [];
{
  const dummyArrayBuffer = new ArrayBuffer();
  for (const flushFlag of kFlushFlagList) {
    kFlushBuffers[flushFlag] = Buffer.from(dummyArrayBuffer);
    kFlushBuffers[flushFlag][kFlushFlag] = flushFlag;
  }
}

ZlibBase.prototype.flush = function(this: ZlibBase, kind?: number | (() => void), callback?: () => void): void {
  if (typeof kind === 'function' || (kind === undefined && !callback)) {
    callback = kind;
    kind = this._defaultFullFlushFlag;
  }

  const flag: number = checkRangesOrGetDefault(
    kind, 'kind',
    FLUSH_BOUND[this._flushBoundIdx][0], FLUSH_BOUND[this._flushBoundIdx][1],
    this._defaultFullFlushFlag);

  if (this.writableFinished) {
    if (callback)
      process.nextTick(callback);
  } else if (this.writableEnded) {
    if (callback)
      this.once('end', callback);
  } else {
    this.write(kFlushBuffers[flag], '', callback);
  }
};

ZlibBase.prototype.close = function(this: ZlibBase, callback?: () => void): void {
  if (callback) finished(this, callback);
  this.destroy();
};

ZlibBase.prototype._destroy = function(this: ZlibBase, err: Error | null, callback: (error?: Error | null) => void): void {
  _close(this);
  callback(err);
};

ZlibBase.prototype._transform = function(this: ZlibBase, chunk: Chunk, encoding: string, cb: TransformCallback): void {
  let flushFlag = this._defaultFlushFlag;
  // We use a 'fake' zero-length chunk to carry information about flushes from
  // the public API to the actual stream implementation.
  const asked = chunk[kFlushFlag];
  if (typeof asked === 'number') {
    flushFlag = asked;
  }

  // For the last chunk, also apply `_finishFlushFlag`.
  if (this.writableEnded && this.writableLength === chunk.byteLength) {
    flushFlag = maxFlush(flushFlag, this._finishFlushFlag);
  }
  processChunk(this, chunk, flushFlag, cb);
};

ZlibBase.prototype._processChunk = function(
  this: ZlibBase,
  chunk: Uint8Array,
  flushFlag: number,
  cb?: TransformCallback,
): Buffer | void {
  // _processChunk() is left for backwards compatibility
  if (typeof cb === 'function')
    processChunk(this, chunk, flushFlag, cb);
  else
    return processChunkSync(this, chunk, flushFlag);
};

function processChunkSync(self: ZlibBase, chunk: Uint8Array, flushFlag: number): Buffer {
  const handle = self._handle;
  assert(handle, 'zlib binding closed');
  let error: Error | undefined;
  self.on('error', function onError(er: Error) {
    error = er;
  });

  // What node_zlib.cc checks of each `writeSync`.
  if (chunk.byteLength > TypedArrayPrototypeGetByteLength(chunk)) throw outOfBounds('input');
  if (self._outOffset > self._chunkSize) throw outOfBounds('output');

  // Vela: one call for all of it, where Node goes on by `_chunkSize` with `writeSync`.
  const { 0: left, 1: output, 2: failure } = handle.writeAll(flushFlag, chunk, self._maxOutputLength);
  if (output.byteLength > self._maxOutputLength) {
    _close(self);
    throw new ERR_BUFFER_TOO_LARGE(self._maxOutputLength);
  }
  if (failure !== undefined) handle.onerror(failure[0], failure[1], failure[2]);
  if (error)
    throw error;
  else if (self[kError])
    throw self[kError];

  if (left > 0 && self._rejectGarbageAfterEnd) {
    _close(self);
    throw new ERR_TRAILING_JUNK_AFTER_STREAM_END();
  }

  self.bytesWritten = chunk.byteLength - left;
  _close(self);
  return new FastBuffer(output.buffer, output.byteOffset, output.byteLength) as Buffer;
}

function processChunk(self: ZlibBase, chunk: Uint8Array, flushFlag: number, cb: TransformCallback): void {
  const handle = self._handle;
  if (!handle) return process.nextTick(cb);

  handle.buffer = chunk;
  handle.cb = cb;
  handle.availOutBefore = self._chunkSize - self._outOffset;
  handle.availInBefore = chunk.byteLength;
  handle.inOff = 0;
  handle.flushFlag = flushFlag;

  handle.write(flushFlag,
               chunk, // in
               0, // in_off
               handle.availInBefore, // in_len
               self._outBuffer, // out
               self._outOffset, // out_off
               handle.availOutBefore); // out_len
}

function processCallback(handle: CompressionStream): void {
  // `handle` is the `_handle` (ZCtx) object. It is
  // important to null out the values once they are no longer needed since
  // `_handle` can stay in memory long after the buffer is needed.
  const self = handle[owner_symbol];
  const state = self._writeState;

  if (self.destroyed) {
    handle.buffer = null;
    handle.cb();
    return;
  }

  const availOutAfter = state[0];
  const availInAfter = state[1];

  const inDelta = handle.availInBefore - availInAfter;
  self.bytesWritten += inDelta;

  const have = handle.availOutBefore - availOutAfter;
  let streamBufferIsFull = false;
  if (have > 0) {
    const out = self._outBuffer.slice(self._outOffset, self._outOffset + have);
    self._outOffset += have;
    streamBufferIsFull = !self.push(out);
  } else {
    assert(have === 0, 'have should not go down');
  }

  if (self.destroyed) {
    handle.cb();
    return;
  }

  // Exhausted the output buffer, or used all the input create a new one.
  if (availOutAfter === 0 || self._outOffset >= self._chunkSize) {
    handle.availOutBefore = self._chunkSize;
    self._outOffset = 0;
    self._outBuffer = Buffer.allocUnsafe(self._chunkSize);
  }

  if (availOutAfter === 0) {
    // Not actually done. Need to reprocess.
    // Also, update the availInBefore to the availInAfter value,
    // so that if we have to hit it a third (fourth, etc.) time,
    // it'll have the correct byte counts.
    handle.inOff += inDelta;
    handle.availInBefore = availInAfter;
    const chunk = handle.buffer;
    if (chunk === null) return;

    if (!streamBufferIsFull) {
      handle.write(handle.flushFlag,
                 chunk, // in
                 handle.inOff, // in_off
                 handle.availInBefore, // in_len
                 self._outBuffer, // out
                 self._outOffset, // out_off
                 self._chunkSize); // out_len
    } else {
      const oldRead = self._read;
      self._read = (n: number) => {
        self._read = oldRead;
        handle.write(handle.flushFlag,
                   chunk, // in
                   handle.inOff, // in_off
                   handle.availInBefore, // in_len
                   self._outBuffer, // out
                   self._outOffset, // out_off
                   self._chunkSize); // out_len
        self._read(n);
      };
    }
    return;
  }

  if (availInAfter > 0) {
    // If we have more input that should be written, but we also have output
    // space available, that means that the compression library was not
    // interested in receiving more data, and in particular that the input
    // stream has ended early.
    // This applies to streams where we don't check data past the end of
    // what was consumed; that is, everything except Gunzip/Unzip.

    if (self._rejectGarbageAfterEnd) {
      const err = new ERR_TRAILING_JUNK_AFTER_STREAM_END();
      self.destroy(err);
      handle.cb(err);
      return;
    }

    self.push(null);
  }

  // Finished with the chunk.
  handle.buffer = null;
  handle.cb();
}

function _close(engine: ZlibBase): void {
  // Caller may invoke .close after a zlib error (which will null _handle)
  engine._handle?.close();
  engine._handle = null;
}

const zlibDefaultOpts = {
  flush: Z_NO_FLUSH,
  finishFlush: Z_FINISH,
  fullFlush: Z_FULL_FLUSH,
};
// Base class for all streams actually backed by zlib and using zlib-specific
// parameters.
const Zlib = function(this: ZlibBase, opts: ZlibOptions | undefined, mode: number): void {
  let windowBits: number = Z_DEFAULT_WINDOWBITS;
  let level: number = Z_DEFAULT_COMPRESSION;
  let memLevel: number = Z_DEFAULT_MEMLEVEL;
  let strategy: number = Z_DEFAULT_STRATEGY;
  let dictionary: ArrayBufferView | ArrayBufferLike | undefined;

  if (opts) {
    // windowBits is special. On the compression side, 0 is an invalid value.
    // But on the decompression side, a value of 0 for windowBits tells zlib
    // to use the window size in the zlib header of the compressed stream.
    if ((opts.windowBits == null || opts.windowBits === 0) &&
        (mode === INFLATE ||
         mode === GUNZIP ||
         mode === UNZIP)) {
      windowBits = 0;
    } else {
      // `{ windowBits: 8 }` is valid for deflate but not gzip.
      const min = Z_MIN_WINDOWBITS + (mode === GZIP ? 1 : 0);
      windowBits = checkRangesOrGetDefault(
        opts.windowBits, 'options.windowBits',
        min, Z_MAX_WINDOWBITS, Z_DEFAULT_WINDOWBITS);
    }

    level = checkRangesOrGetDefault(
      opts.level, 'options.level',
      Z_MIN_LEVEL, Z_MAX_LEVEL, Z_DEFAULT_COMPRESSION);

    memLevel = checkRangesOrGetDefault(
      opts.memLevel, 'options.memLevel',
      Z_MIN_MEMLEVEL, Z_MAX_MEMLEVEL, Z_DEFAULT_MEMLEVEL);

    strategy = checkRangesOrGetDefault(
      opts.strategy, 'options.strategy',
      Z_DEFAULT_STRATEGY, Z_FIXED, Z_DEFAULT_STRATEGY);

    dictionary = opts.dictionary;
    if (dictionary !== undefined && !isArrayBufferView(dictionary)) {
      if (isAnyArrayBuffer(dictionary)) {
        dictionary = Buffer.from(dictionary);
      } else {
        throw new ERR_INVALID_ARG_TYPE(
          'options.dictionary',
          ['Buffer', 'TypedArray', 'DataView', 'ArrayBuffer'],
          dictionary,
        );
      }
    }
  }

  // Ideally, we could let ZlibBase() set up _writeState. I haven't been able
  // to come up with a good solution that doesn't break our internal API,
  // and with it all supported npm versions at the time of writing.
  this._writeState = new Uint32Array(2);
  const handle = new binding.Zlib(
    host.openZlib(mode, windowBits, level, memLevel, strategy, bytesOf(dictionary), opts?.rejectGarbageAfterEnd === true),
    this._writeState,
  );

  FunctionPrototypeCall(ZlibBase, this, opts, mode, handle, zlibDefaultOpts);

  this._level = level;
  this._strategy = strategy;
  this._mode = mode;
} as Function as { prototype: ZlibBase } & Function;
ObjectSetPrototypeOf(Zlib.prototype, ZlibBase.prototype);
ObjectSetPrototypeOf(Zlib, ZlibBase);

/** The bytes of a dictionary. */
function bytesOf(dictionary: ArrayBufferView | ArrayBufferLike | undefined): Uint8Array | undefined {
  if (dictionary === undefined || isUint8Array(dictionary)) return dictionary;
  return isArrayBufferView(dictionary) ?
    new Uint8Array(dictionary.buffer, dictionary.byteOffset, dictionary.byteLength) :
    new Uint8Array(dictionary);
}

// This callback is used by `.params()` to wait until a full flush happened
// before adjusting the parameters. In particular, the call to the native
// `params()` function should not happen while a write is currently in progress
// on the threadpool.
function paramsAfterFlushCallback(this: ZlibBase, level: number, strategy: number, callback?: () => void): void {
  const { _handle: handle } = this;
  assert(handle, 'zlib binding closed');
  handle.params(level, strategy);
  if (!this.destroyed) {
    this._level = level;
    this._strategy = strategy;
    if (callback) callback();
  }
}

Zlib.prototype.params = function params(this: ZlibBase, level: number, strategy: number, callback: () => void): void {
  checkRangesOrGetDefault(level, 'level', Z_MIN_LEVEL, Z_MAX_LEVEL, undefined);
  checkRangesOrGetDefault(strategy, 'strategy', Z_DEFAULT_STRATEGY, Z_FIXED, undefined);

  if (this._level !== level || this._strategy !== strategy) {
    this.flush(
      Z_SYNC_FLUSH,
      FunctionPrototypeBind(paramsAfterFlushCallback, this, level, strategy, callback),
    );
  } else {
    process.nextTick(callback);
  }
};

const Deflate = function(this: unknown, opts?: ZlibOptions): ZlibBase | void {
  if (!(this instanceof Deflate)) {
    return deprecateInstantiation(Deflate, 'DEP0184', opts);
  }
  FunctionPrototypeCall(Zlib, this, opts, DEFLATE);
} as ZlibConstructor;
ObjectSetPrototypeOf(Deflate.prototype, Zlib.prototype);
ObjectSetPrototypeOf(Deflate, Zlib);

const Inflate = function(this: unknown, opts?: ZlibOptions): ZlibBase | void {
  if (!(this instanceof Inflate)) {
    return deprecateInstantiation(Inflate, 'DEP0184', opts);
  }
  FunctionPrototypeCall(Zlib, this, opts, INFLATE);
} as ZlibConstructor;
ObjectSetPrototypeOf(Inflate.prototype, Zlib.prototype);
ObjectSetPrototypeOf(Inflate, Zlib);

const Gzip = function(this: unknown, opts?: ZlibOptions): ZlibBase | void {
  if (!(this instanceof Gzip)) {
    return deprecateInstantiation(Gzip, 'DEP0184', opts);
  }
  FunctionPrototypeCall(Zlib, this, opts, GZIP);
} as ZlibConstructor;
ObjectSetPrototypeOf(Gzip.prototype, Zlib.prototype);
ObjectSetPrototypeOf(Gzip, Zlib);

const Gunzip = function(this: unknown, opts?: ZlibOptions): ZlibBase | void {
  if (!(this instanceof Gunzip)) {
    return deprecateInstantiation(Gunzip, 'DEP0184', opts);
  }
  FunctionPrototypeCall(Zlib, this, opts, GUNZIP);
} as ZlibConstructor;
ObjectSetPrototypeOf(Gunzip.prototype, Zlib.prototype);
ObjectSetPrototypeOf(Gunzip, Zlib);

const DeflateRaw = function(this: unknown, opts?: ZlibOptions): ZlibBase | void {
  if (opts && opts.windowBits === 8) opts.windowBits = 9;
  if (!(this instanceof DeflateRaw)) {
    return deprecateInstantiation(DeflateRaw, 'DEP0184', opts);
  }
  FunctionPrototypeCall(Zlib, this, opts, DEFLATERAW);
} as ZlibConstructor;
ObjectSetPrototypeOf(DeflateRaw.prototype, Zlib.prototype);
ObjectSetPrototypeOf(DeflateRaw, Zlib);

const InflateRaw = function(this: unknown, opts?: ZlibOptions): ZlibBase | void {
  if (!(this instanceof InflateRaw)) {
    return deprecateInstantiation(InflateRaw, 'DEP0184', opts);
  }
  FunctionPrototypeCall(Zlib, this, opts, INFLATERAW);
} as ZlibConstructor;
ObjectSetPrototypeOf(InflateRaw.prototype, Zlib.prototype);
ObjectSetPrototypeOf(InflateRaw, Zlib);

const Unzip = function(this: unknown, opts?: ZlibOptions): ZlibBase | void {
  if (!(this instanceof Unzip)) {
    return deprecateInstantiation(Unzip, 'DEP0184', opts);
  }
  FunctionPrototypeCall(Zlib, this, opts, UNZIP);
} as ZlibConstructor;
ObjectSetPrototypeOf(Unzip.prototype, Zlib.prototype);
ObjectSetPrototypeOf(Unzip, Zlib);

type SyncMethod = (buffer: InputType, opts?: ZlibOptions) => Buffer | BufferAndEngine;
interface AsyncMethod {
  (buffer: InputType, callback: CompressCallback): void;
  (buffer: InputType, opts: ZlibOptions | undefined, callback: CompressCallback): void;
}
type ZlibClass = new (opts?: ZlibOptions) => ZlibBase;

function createSyncMethod(ctor: ZlibClass): SyncMethod {
  return function syncBufferWrapper(buffer, opts) {
    return zlibBufferSync(new ctor(opts), buffer);
  };
}

function createAsyncMethod(
  ctor: ZlibClass,
  prepareOpts?: (buffer: InputType, opts: ZlibOptions | undefined) => ZlibOptions | undefined,
): AsyncMethod {
  return function asyncBufferWrapper(buffer: InputType, opts: ZlibOptions | CompressCallback | undefined, callback?: CompressCallback): void {
    if (typeof opts === 'function') {
      callback = opts;
      opts = {};
    }
    if (prepareOpts !== undefined) {
      opts = prepareOpts(buffer, opts);
    }
    return zlibBuffer(new ctor(opts), buffer, callback as CompressCallback);
  };
}

// zstdCompress() writes the input and ends the frame in separate calls, so
// unlike zstdCompressSync() zstd cannot infer the input size and sizes its
// tables for an unbounded stream. Pledge the size, which is known up front.
function withPledgedSrcSize(buffer: InputType, opts: ZlibOptions | undefined): ZlibOptions | undefined {
  if (opts?.pledgedSrcSize !== undefined) {
    return opts;
  }
  let pledgedSrcSize: number;
  if (typeof buffer === 'string') {
    // The stream encodes strings with defaultEncoding, so only a UTF-8 length
    // is known to match what gets written.
    const encoding = opts?.defaultEncoding;
    if (encoding != null && encoding !== 'utf8' && encoding !== 'utf-8') {
      return opts;
    }
    pledgedSrcSize = Buffer.byteLength(buffer);
  } else if (isArrayBufferView(buffer) || isAnyArrayBuffer(buffer)) {
    pledgedSrcSize = buffer.byteLength;
  } else {
    // Leave invalid input to the existing validation.
    return opts;
  }
  return { ...opts, pledgedSrcSize };
}

function maxOf(prefix: string): number {
  let max = 0;
  for (const { 0: key, 1: value } of ObjectEntries(constants)) {
    if (value !== null && StringPrototypeStartsWith(key, prefix)) max = MathMax(max, value);
  }
  return max;
}

const kMaxBrotliParam = maxOf('BROTLI_PARAM_');
const brotliInitParamsArray = new Uint32Array(kMaxBrotliParam + 1);

/** Fills `params` with those of `opts`, by key; one that is not given is -1. */
function initParams(
  opts: ZlibOptions | undefined,
  params: Uint32Array,
  maxParam: number,
  InvalidParam: new (key: string) => Error,
): void {
  TypedArrayPrototypeFill(params, -1);
  const given = opts?.params;
  if (!given) return;
  const keys = ObjectKeys(given);
  for (let i = 0; i < keys.length; i++) {
    const origKey = keys[i];
    const key = +origKey;
    if (NumberIsNaN(key) || key < 0 || key > maxParam ||
        (params[key] | 0) !== -1) {
      throw new InvalidParam(origKey);
    }

    const value = given[origKey];
    if (typeof value !== 'number' && typeof value !== 'boolean') {
      throw new ERR_INVALID_ARG_TYPE('options.params[key]',
                                     'number', value);
    }
    params[key] = +value;
  }
}

function checkedDictionary(opts: ZlibOptions | undefined): Uint8Array | undefined {
  const dictionary = opts?.dictionary;
  if (dictionary !== undefined && !isArrayBufferView(dictionary) && !isAnyArrayBuffer(dictionary)) {
    throw new ERR_INVALID_ARG_TYPE(
      'options.dictionary',
      ['Buffer', 'TypedArray', 'DataView', 'ArrayBuffer'],
      dictionary,
    );
  }
  return bytesOf(dictionary);
}

/** What node_zlib.cc's `ZstdStream::Init` says of a `pledgedSrcSize` it does not take. */
function checkPledgedSrcSize(size: unknown): void {
  if (typeof size !== 'number') throw nativeError(TypeError, 'ERR_INVALID_ARG_TYPE', 'pledgedSrcSize must be a number');
  if (!NumberIsSafeInteger(size)) {
    throw nativeError(RangeError, 'ERR_OUT_OF_RANGE', 'pledgedSrcSize must be a safe integer');
  }
  if (size < 0) throw nativeError(RangeError, 'ERR_OUT_OF_RANGE', 'pledgedSrcSize must be non-negative');
}

/** A native engine of brotli or zstd, or node_zlib.cc's error. */
function openEngine(
  mode: number, params: Uint32Array, size: number | undefined, dictionary: Uint8Array | undefined, rejectsGarbage: boolean,
): number {
  if (size !== undefined) checkPledgedSrcSize(size);
  const { 0: id, 1: failure } = host.open(mode, params, size, dictionary, rejectsGarbage);
  if (failure !== undefined) {
    // Brotli's says no more than that in Node.
    const brotli = mode === BROTLI_DECODE || mode === BROTLI_ENCODE;
    throw new ERR_ZLIB_INITIALIZATION_FAILED(brotli ? 'Initialization failed' : failure[0]);
  }
  return id;
}

const brotliDefaultOpts = {
  flush: BROTLI_OPERATION_PROCESS,
  finishFlush: BROTLI_OPERATION_FINISH,
  fullFlush: BROTLI_OPERATION_FLUSH,
};
const Brotli = function(this: ZlibBase, opts: ZlibOptions | undefined, mode: number): void {
  assert(mode === BROTLI_DECODE || mode === BROTLI_ENCODE);

  initParams(opts, brotliInitParamsArray, kMaxBrotliParam, ERR_BROTLI_INVALID_PARAM);
  const id = openEngine(mode, brotliInitParamsArray, undefined, checkedDictionary(opts), opts?.rejectGarbageAfterEnd === true);
  this._writeState = new Uint32Array(2);
  const handle = mode === BROTLI_DECODE ?
    new binding.BrotliDecoder(id, this._writeState) : new binding.BrotliEncoder(id, this._writeState);

  FunctionPrototypeCall(ZlibBase, this, opts, mode, handle, brotliDefaultOpts);
} as Function as { prototype: ZlibBase } & Function;
ObjectSetPrototypeOf(Brotli.prototype, Zlib.prototype);
ObjectSetPrototypeOf(Brotli, Zlib);

const BrotliCompress = function(this: unknown, opts?: ZlibOptions): ZlibBase | void {
  if (!(this instanceof BrotliCompress)) {
    return deprecateInstantiation(BrotliCompress, 'DEP0184', opts);
  }
  FunctionPrototypeCall(Brotli, this, opts, BROTLI_ENCODE);
} as ZlibConstructor;
ObjectSetPrototypeOf(BrotliCompress.prototype, Brotli.prototype);
ObjectSetPrototypeOf(BrotliCompress, Brotli);

const BrotliDecompress = function(this: unknown, opts?: ZlibOptions): ZlibBase | void {
  if (!(this instanceof BrotliDecompress)) {
    return deprecateInstantiation(BrotliDecompress, 'DEP0184', opts);
  }
  FunctionPrototypeCall(Brotli, this, opts, BROTLI_DECODE);
} as ZlibConstructor;
ObjectSetPrototypeOf(BrotliDecompress.prototype, Brotli.prototype);
ObjectSetPrototypeOf(BrotliDecompress, Brotli);

const zstdDefaultOpts = {
  flush: ZSTD_e_continue,
  finishFlush: ZSTD_e_end,
  fullFlush: ZSTD_e_flush,
};
class Zstd extends (ZlibBase as Function as new (
  opts: ZlibOptions | undefined, mode: number, handle: CompressionStream, flags: FlushFlags,
) => ZlibBase) {
  constructor(opts: ZlibOptions | undefined, mode: number, initParamsArray: Uint32Array, maxParam: number) {
    assert(mode === ZSTD_COMPRESS || mode === ZSTD_DECOMPRESS);

    initParams(opts, initParamsArray, maxParam, ERR_ZSTD_INVALID_PARAM);
    const id = openEngine(
      mode, initParamsArray, opts?.pledgedSrcSize, checkedDictionary(opts), opts?.rejectGarbageAfterEnd === true);
    const writeState = new Uint32Array(2);
    const handle = mode === ZSTD_COMPRESS ?
      new binding.ZstdCompress(id, writeState) : new binding.ZstdDecompress(id, writeState);

    super(opts, mode, handle, zstdDefaultOpts);
    this._writeState = writeState;
  }
}

const kMaxZstdCParam = maxOf('ZSTD_c_');
const zstdInitCParamsArray = new Uint32Array(kMaxZstdCParam + 1);

class ZstdCompress extends Zstd {
  constructor(opts?: ZlibOptions) {
    super(opts, ZSTD_COMPRESS, zstdInitCParamsArray, kMaxZstdCParam);
  }
}

const kMaxZstdDParam = maxOf('ZSTD_d_');
const zstdInitDParamsArray = new Uint32Array(kMaxZstdDParam + 1);

class ZstdDecompress extends Zstd {
  constructor(opts?: ZlibOptions) {
    super(opts, ZSTD_DECOMPRESS, zstdInitDParamsArray, kMaxZstdDParam);
  }
}

function createFunction(ctor: ZlibClass): (options?: ZlibOptions) => ZlibBase {
  return assignFunctionName(`create${ctor.name}`, function(options?: ZlibOptions) {
    return new ctor(options);
  });
}

function crc32(data: string | ArrayBufferView, value = 0): number {
  if (typeof data !== 'string' && !isArrayBufferView(data)) {
    throw new ERR_INVALID_ARG_TYPE('data', ['Buffer', 'TypedArray', 'DataView', 'string'], data);
  }
  validateUint32(value, 'value');
  return host.crc32(
    typeof data === 'string' ? Buffer.from(data) : new Uint8Array(data.buffer, data.byteOffset, data.byteLength),
    value,
  );
}

const zlib = {
  crc32,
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

  // Convenience methods.
  // compress/decompress a string or buffer in one step.
  deflate: createAsyncMethod(Deflate),
  deflateSync: createSyncMethod(Deflate),
  gzip: createAsyncMethod(Gzip),
  gzipSync: createSyncMethod(Gzip),
  deflateRaw: createAsyncMethod(DeflateRaw),
  deflateRawSync: createSyncMethod(DeflateRaw),
  unzip: createAsyncMethod(Unzip),
  unzipSync: createSyncMethod(Unzip),
  inflate: createAsyncMethod(Inflate),
  inflateSync: createSyncMethod(Inflate),
  gunzip: createAsyncMethod(Gunzip),
  gunzipSync: createSyncMethod(Gunzip),
  inflateRaw: createAsyncMethod(InflateRaw),
  inflateRawSync: createSyncMethod(InflateRaw),
  brotliCompress: createAsyncMethod(BrotliCompress),
  brotliCompressSync: createSyncMethod(BrotliCompress),
  brotliDecompress: createAsyncMethod(BrotliDecompress),
  brotliDecompressSync: createSyncMethod(BrotliDecompress),
  zstdCompress: createAsyncMethod(ZstdCompress, withPledgedSrcSize),
  zstdCompressSync: createSyncMethod(ZstdCompress),
  zstdDecompress: createAsyncMethod(ZstdDecompress),
  zstdDecompressSync: createSyncMethod(ZstdDecompress),

  createDeflate: createFunction(Deflate),
  createInflate: createFunction(Inflate),
  createDeflateRaw: createFunction(DeflateRaw),
  createInflateRaw: createFunction(InflateRaw),
  createGzip: createFunction(Gzip),
  createGunzip: createFunction(Gunzip),
  createUnzip: createFunction(Unzip),
  createBrotliCompress: createFunction(BrotliCompress),
  createBrotliDecompress: createFunction(BrotliDecompress),
  createZstdCompress: createFunction(ZstdCompress),
  createZstdDecompress: createFunction(ZstdDecompress),
  constants,
  codes: ObjectFreeze(codes),
};

for (const { 0: key, 1: { value } } of ObjectEntries(ObjectGetOwnPropertyDescriptors(zlib))) {
  if (StringPrototypeStartsWith(key, 'create')) {
    ObjectDefineProperty(zlib, key, { __proto__: null, writable: false, value });
  }
}
// The ZIP archive API (experimental), which is loaded when the first of it is asked for.
type ZipExports = typeof import('node:internal/zip/public').default;
const zipNames: (keyof ZipExports)[] = [
  'ZipEntry', 'ZipFile', 'ZipBuffer', 'createZipArchive', 'createZipArchiveSync', 'zipFiles',
  'getMaxZipContentSize', 'setMaxZipContentSize',
];
for (let i = 0; i < zipNames.length; i++) {
  const name = zipNames[i];
  ObjectDefineProperty(zlib, name, {
    __proto__: null,
    configurable: true,
    enumerable: true,
    get(): unknown {
      const value = (require('node:internal/zip/public') as { default: ZipExports }).default[name];
      ObjectDefineProperty(zlib, name, { __proto__: null, configurable: true, enumerable: true, writable: false, value });
      return value;
    },
  });
}
ObjectDefineProperties(zlib, {
  constants: { __proto__: null, configurable: false, writable: false },
  codes: { __proto__: null, configurable: false, writable: false },
});

// These should be considered deprecated
// expose all the zlib constants
for (const { 0: key, 1: value } of ObjectEntries(constants)) {
  if (StringPrototypeStartsWith(key, 'BROTLI')) continue;
  ObjectDefineProperty(zlib, key, {
    __proto__: null,
    configurable: false,
    enumerable: false,
    value,
    writable: false,
  });
}

export type { CompressionStream, Constants };
export default zlib as typeof zlib & ZipExports;
// For `internal/streams/iter/transform`.
export {
  binding,
  brotliInitParamsArray,
  bytesOf,
  constants,
  kMaxBrotliParam,
  kMaxZstdCParam,
  kMaxZstdDParam,
  openEngine,
  zstdInitCParamsArray,
  zstdInitDParamsArray,
};
