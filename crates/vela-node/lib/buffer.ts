// Copyright Joyent, Inc. and other Node contributors.
//
// Permission is hereby granted, free of charge, to any person obtaining a
// copy of this software and associated documentation files (the
// "Software"), to deal in the Software without restriction, including
// without limitation the rights to use, copy, modify, merge, publish,
// distribute, sublicense, and/or sell copies of the Software, and to permit
// persons to whom the Software is furnished to do so, subject to the
// following conditions:
//
// The above copyright notice and this permission notice shall be included
// in all copies or substantial portions of the Software.
//
// THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS
// OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF
// MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN
// NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM,
// DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR
// OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE
// USE OR OTHER DEALINGS IN THE SOFTWARE.

// Ported from Node.js v26.12.1, lib/buffer.js (MIT: see crates/vela-node/LICENSE).
// The code is Node's; Vela's changes are types, ES module imports and exports, and
// `internalBinding('buffer')` as vela:node/buffer_binding gives it (host functions
// in `vela:node/buffer` behind node_buffer.cc's checks). `Buffer` is defined before the
// lines that use it (Node's is a hoisted function declaration). Vela has no ICU, so
// `transcode` throws ERR_METHOD_NOT_IMPLEMENTED (as Node does without Intl it is
// undefined there).

import assert from 'node:internal/assert';
import { Blob, File } from 'node:internal/blob';
import {
  codes,
} from 'node:internal/errors';
import {
  customInspectSymbol,
  lazyDOMException,
  normalizeEncoding,
  kIsEncodingSymbol,
  encodingsMap,
} from 'node:internal/util';
import {
  isAnyArrayBuffer,
  isArrayBufferView,
  isUint8Array,
  isTypedArray,
} from 'node:internal/util/types';
import {
  inspect as utilInspect,
  type InspectOptionsStylized,
} from 'node:internal/util/inspect';
import {
  validateArray,
  validateBuffer,
  validateInteger,
  validateNumber,
  validateString,
} from 'node:internal/validators';
import {
  FastBuffer,
  markAsUntransferable,
  addBufferPrototypeMethods,
  createUnsafeBuffer,
  createUnsafeAlignedBuffer,
  alignmentPadding,
  asciiWrite,
  latin1Write,
  utf8Write,
  type AnyValue,
  type BufferJSON,
} from 'node:internal/buffer';
import {
  byteLengthUtf8,
  compare as _compare,
  compareOffset,
  copy as _copy,
  fill as bindingFill,
  isAscii as bindingIsAscii,
  isLatin1 as bindingIsLatin1,
  isUtf8 as bindingIsUtf8,
  stringLengthUtf8 as bindingStringLengthUtf8,
  indexOfBuffer,
  indexOfNumber,
  indexOfString,
  swap16 as _swap16,
  swap32 as _swap32,
  swap64 as _swap64,
  kMaxLength,
  kStringMaxLength,
  atob as _atob,
  btoa as _btoa,
  asciiSlice,
  base64Slice,
  base64urlSlice,
  latin1Slice,
  hexSlice,
  ucs2Slice,
  utf8Slice,
  base64Write,
  base64urlWrite,
  hexWrite,
  ucs2Write,
} from 'vela:node/buffer_binding';

const {
  Array,
  ArrayBufferIsView,
  ArrayIsArray,
  ArrayPrototypeForEach,
  MathCeil,
  MathFloor,
  MathMin,
  MathTrunc,
  NumberIsInteger,
  NumberIsNaN,
  NumberMAX_SAFE_INTEGER,
  NumberMIN_SAFE_INTEGER,
  ObjectDefineProperties,
  ObjectDefineProperty,
  ObjectPrototypeHasOwnProperty,
  ObjectSetPrototypeOf,
  ReflectGet,
  ReflectSet,
  RegExpPrototypeSymbolReplace,
  StringPrototypeCharCodeAt,
  StringPrototypeSlice,
  StringPrototypeToLowerCase,
  StringPrototypeTrim,
  SymbolSpecies,
  TypedArrayPrototypeFill,
  TypedArrayPrototypeGetBuffer,
  TypedArrayPrototypeGetByteLength,
  TypedArrayPrototypeGetByteOffset,
  TypedArrayPrototypeGetLength,
  TypedArrayPrototypeSet,
  TypedArrayPrototypeSubarray,
  Uint8Array,
  Boolean,
} = primordials;
// Read on its own, with its type: destructuring widens a unique symbol to `symbol`.
const SymbolToPrimitive: typeof Symbol.toPrimitive = primordials.SymbolToPrimitive;

const {
  constants: {
    ALL_PROPERTIES,
    ONLY_ENUMERABLE,
  },
  getOwnNonIndexProperties,
  isInsideNodeModules,
} = internalBinding('util');

const {
  ERR_BUFFER_OUT_OF_BOUNDS,
  ERR_INVALID_ARG_TYPE,
  ERR_INVALID_ARG_VALUE,
  ERR_INVALID_BUFFER_SIZE,
  ERR_METHOD_NOT_IMPLEMENTED,
  ERR_MISSING_ARGS,
  ERR_OUT_OF_RANGE,
  ERR_UNKNOWN_ENCODING,
} = codes;
// Provide validateInteger() but with kMaxLength as the default maximum value.
// Vela: a function, so TypeScript can give it its assertion.
function validateOffset(value: unknown, name: string, min = 0, max = kMaxLength): asserts value is number {
  validateInteger(value, name, min, max);
}

/** A Buffer: Node's `FastBuffer`, whose prototype is `Buffer.prototype`. */
type Buffer = FastBuffer;

/** An object `Buffer.from` reads as an array-like (by `length`) or as `toJSON` gives. */
interface BufferSourceObject {
  readonly length?: unknown;
  readonly buffer?: unknown;
  readonly type?: unknown;
  readonly data?: unknown;
}

/** An object that may convert itself (`Symbol.toPrimitive`). */
interface Convertible {
  [Symbol.toPrimitive]?: unknown;
}

/** One of the encodings' operations (`encodingOps`). */
interface EncodingOps {
  encoding: string;
  encodingVal: number;
  byteLength(string: string): number;
  write(buf: Uint8Array, string: string, offset?: number, length?: number): number;
  slice(buf: Uint8Array, start?: number, end?: number): string;
  indexOf(buf: Uint8Array, val: string, byteOffset: number, dir: boolean, end: unknown): number;
}

/** `Buffer`: callable (deprecated) and constructible, with its static methods. */
interface BufferConstructor {
  (arg: unknown, encodingOrOffset?: string | number, length?: number): Buffer;
  new (arg: unknown, encodingOrOffset?: string | number, length?: number): Buffer;
  prototype: Buffer;
  poolSize: number;
  from(value: unknown, encodingOrOffset?: string | number, length?: number): Buffer;
  copyBytesFrom(view: TypedArray, offset?: number, length?: number): Buffer;
  of(...items: number[]): Buffer;
  alloc(size: number, fill?: unknown, encoding?: AnyValue): Buffer;
  allocUnsafe(size: number, alignment?: number): Buffer;
  allocUnsafeSlow(size: number, alignment?: number): Buffer;
  isBuffer(b: unknown): b is Buffer;
  compare(buf1: Uint8Array, buf2: Uint8Array): number;
  isEncoding(encoding: unknown): boolean;
  concat(list: readonly Uint8Array[], length?: number): Buffer;
  byteLength(string: string | ArrayBufferView | ArrayBufferLike, encoding?: AnyValue): number;
  stringLength(input: ArrayBufferView | ArrayBufferLike, encoding?: string): number;
}

/**
 * The Buffer() constructor is deprecated in documentation and should not be
 * used moving forward. Rather, developers should use one of the three new
 * factory APIs: Buffer.from(), Buffer.allocUnsafe() or Buffer.alloc() based on
 * their specific needs. There is no runtime deprecation because of the extent
 * to which the Buffer constructor is used in the ecosystem currently -- a
 * runtime deprecation would introduce too much breakage at this time. It's not
 * likely that the Buffer constructors would ever actually be removed.
 * Deprecation Code: DEP0005
 * @returns {Buffer}
 */
// Vela: an anonymous function expression (named `Buffer` by its binding), so `Buffer`
// inside it is the binding, typed as the constructor it is.
const Buffer: BufferConstructor = function(this: unknown, arg: unknown, encodingOrOffset?: string | number,
                                           length?: number): Buffer {
  showFlaggedDeprecation();
  // Common case.
  if (typeof arg === 'number') {
    if (typeof encodingOrOffset === 'string') {
      throw new ERR_INVALID_ARG_TYPE('string', 'string', arg);
    }
    return Buffer.alloc(arg);
  }
  return Buffer.from(arg, encodingOrOffset, length);
} as BufferConstructor;

FastBuffer.prototype.constructor = Buffer;
Buffer.prototype = FastBuffer.prototype;
addBufferPrototypeMethods(Buffer.prototype);

const constants = ObjectDefineProperties({}, {
  MAX_LENGTH: {
    __proto__: null,
    value: kMaxLength,
    writable: false,
    enumerable: true,
  },
  MAX_STRING_LENGTH: {
    __proto__: null,
    value: kStringMaxLength,
    writable: false,
    enumerable: true,
  },
});

// The largest alignment accepted by `Buffer.allocUnsafeSlow()`. Any plausible
// I/O alignment requirement (logical block size, memory page size, huge page
// size) is well below this.
const kMaxAlignment = 2 ** 30;

// Slices handed out of the pool are 8 byte aligned relative to the start of the
// pool, so aligning the pool itself to a cache line keeps them from straddling
// one more cache line than their size requires.
const kPoolAlignment = 64;

Buffer.poolSize = 64 * 1024;
// The pool offset (`poolState[3]`) is relative to `poolBase`, which is where the pool starts inside
// `allocPool`. The pool is over-allocated to be able to align it, so `poolBase`
// is not necessarily 0.
let poolSize: number, poolBase: number, allocPool: ArrayBuffer, allocBuffer: Buffer;
// Shared with the VM's direct `Buffer.concat`: `[allocPool, poolSize, poolBase, poolOffset]`.
const poolState: [ArrayBuffer | undefined, number, number, number] = [undefined, 0, 0, 0];

function createPool(): void {
  poolSize = Buffer.poolSize;
  allocBuffer = createUnsafeAlignedBuffer(poolSize, kPoolAlignment);
  allocPool = allocBuffer.buffer;
  poolBase = TypedArrayPrototypeGetByteOffset(allocBuffer);
  markAsUntransferable(allocPool);
  poolState[0] = allocPool;
  poolState[1] = poolSize;
  poolState[2] = poolBase;
  poolState[3] = 0;
}
createPool();
// Vela: Node makes the pool again when a startup snapshot it is building is deserialized;
// Vela builds none.

function alignPool(): void {
  // Ensure aligned slices
  if (poolState[3] & 0x7) {
    poolState[3] |= 0x7;
    poolState[3]++;
  }
}

let bufferWarningAlreadyEmitted = false;
let nodeModulesCheckCounter = 0;
const bufferWarning = 'Buffer() is deprecated due to security and usability ' +
                      'issues. Please use the Buffer.alloc(), ' +
                      'Buffer.allocUnsafe(), or Buffer.from() methods instead.';

// Vela: Node's `--pending-deprecation`, which Vela takes from the environment only.
function pendingDeprecation(): boolean {
  const { getOptionValue } = require('node:internal/options') as typeof import('node:internal/options');
  return Boolean(getOptionValue('--pending-deprecation'));
}

function showFlaggedDeprecation(): void {
  if (bufferWarningAlreadyEmitted ||
      ++nodeModulesCheckCounter > 10000 ||
      (!pendingDeprecation() &&
       isInsideNodeModules(3))) {
    // We don't emit a warning, because we either:
    // - Already did so, or
    // - Already checked too many times whether a call is coming
    //   from node_modules and want to stop slowing down things, or
    // - We aren't running with `--pending-deprecation` enabled,
    //   and the code is inside `node_modules`.
    // - If the topmost non-internal frame is not inside `node_modules`.
    return;
  }

  process.emitWarning(bufferWarning, 'DeprecationWarning', 'DEP0005');
  bufferWarningAlreadyEmitted = true;
}

function toInteger(n: number, defaultVal: number): number {
  n = +n;
  if (!NumberIsNaN(n) &&
      n >= NumberMIN_SAFE_INTEGER &&
      n <= NumberMAX_SAFE_INTEGER) {
    return ((n % 1) === 0 ? n : MathFloor(n));
  }
  return defaultVal;
}

function copyImpl(source: unknown, target: unknown, targetStart?: number, sourceStart?: number,
                  sourceEnd?: number): number {
  if (!ArrayBufferIsView(source))
    throw new ERR_INVALID_ARG_TYPE('source', ['Buffer', 'Uint8Array'], source);
  if (!ArrayBufferIsView(target))
    throw new ERR_INVALID_ARG_TYPE('target', ['Buffer', 'Uint8Array'], target);

  if (targetStart === undefined) {
    targetStart = 0;
  } else {
    targetStart = NumberIsInteger(targetStart) ? targetStart : toInteger(targetStart, 0);
    if (targetStart < 0)
      throw new ERR_OUT_OF_RANGE('targetStart', '>= 0', targetStart);
  }

  if (sourceStart === undefined) {
    sourceStart = 0;
  } else {
    sourceStart = NumberIsInteger(sourceStart) ? sourceStart : toInteger(sourceStart, 0);
    if (sourceStart < 0 || sourceStart > source.byteLength)
      throw new ERR_OUT_OF_RANGE('sourceStart', `>= 0 && <= ${source.byteLength}`, sourceStart);
  }

  if (sourceEnd === undefined) {
    sourceEnd = source.byteLength;
  } else {
    sourceEnd = NumberIsInteger(sourceEnd) ? sourceEnd : toInteger(sourceEnd, 0);
    if (sourceEnd < 0)
      throw new ERR_OUT_OF_RANGE('sourceEnd', '>= 0', sourceEnd);
  }

  if (targetStart >= target.byteLength || sourceStart >= sourceEnd)
    return 0;

  return _copyActual(source, target, targetStart, sourceStart, sourceEnd);
}

function _copyActual(source: ArrayBufferView, target: ArrayBufferView, targetStart: number, sourceStart: number,
                     sourceEnd: number): number {
  if (sourceEnd - sourceStart > target.byteLength - targetStart)
    sourceEnd = sourceStart + target.byteLength - targetStart;

  let nb = sourceEnd - sourceStart;
  const sourceLen = source.byteLength - sourceStart;
  if (nb > sourceLen)
    nb = sourceLen;

  if (nb <= 0)
    return 0;

  // `_copy` returns the number of bytes actually copied, which is `nb` except
  // when the target is backed by a detached or immutable ArrayBuffer, in which
  // case nothing is copied and it returns 0.
  return _copy(source, target, targetStart, sourceStart, nb);
}

ObjectDefineProperty(Buffer, SymbolSpecies, {
  __proto__: null,
  enumerable: false,
  configurable: true,
  get() { return FastBuffer; },
});

/**
 * Functionally equivalent to Buffer(arg, encoding) but throws a TypeError
 * if value is a number.
 * Buffer.from(str[, encoding])
 * Buffer.from(array)
 * Buffer.from(buffer)
 * Buffer.from(arrayBuffer[, byteOffset[, length]])
 * @param {any} value
 * @param {BufferEncoding|number} encodingOrOffset
 * @param {number} [length]
 * @returns {Buffer}
 */
Buffer.from = function from(value: unknown, encodingOrOffset?: string | number, length?: number): Buffer {
  if (typeof value === 'string')
    return fromString(value, encodingOrOffset);

  if (typeof value === 'object' && value !== null) {
    if (isAnyArrayBuffer(value))
      return fromArrayBuffer(value, encodingOrOffset, length);

    const valueOf = value.valueOf && value.valueOf();
    if (valueOf != null &&
        valueOf !== value &&
        (typeof valueOf === 'string' || typeof valueOf === 'object')) {
      return from(valueOf, encodingOrOffset, length);
    }

    const b = fromObject(value);
    if (b)
      return b;

    // Vela: `value` seen as what may convert itself, for TypeScript.
    const convertible: Convertible = value;
    if (typeof convertible[SymbolToPrimitive] === 'function') {
      const primitive = convertible[SymbolToPrimitive]('string');
      if (typeof primitive === 'string') {
        return fromString(primitive, encodingOrOffset);
      }
    }
  }

  throw new ERR_INVALID_ARG_TYPE(
    'first argument',
    ['string', 'Buffer', 'ArrayBuffer', 'Array', 'Array-like Object'],
    value,
  );
};

/**
 * Creates the Buffer as a copy of the underlying ArrayBuffer of the view
 * rather than the contents of the view.
 * @param {TypedArray} view
 * @param {number} [offset]
 * @param {number} [length]
 * @returns {Buffer}
 */
Buffer.copyBytesFrom = function copyBytesFrom(view: TypedArray, offset?: number, length?: number): Buffer {
  if (!isTypedArray(view)) {
    throw new ERR_INVALID_ARG_TYPE('view', [ 'TypedArray' ], view);
  }

  const viewLength = TypedArrayPrototypeGetLength(view);
  if (viewLength === 0) {
    return new FastBuffer();
  }

  let start = 0;
  let end = viewLength;

  if (offset !== undefined) {
    validateInteger(offset, 'offset', 0);
    if (offset >= viewLength) return new FastBuffer();
    start = offset;
  }

  if (length !== undefined) {
    validateInteger(length, 'length', 0);
    // The old code used TypedArrayPrototypeSlice which clamps internally.
    end = MathMin(start + length, viewLength);
  }

  if (end <= start) return new FastBuffer();

  const viewByteLength = TypedArrayPrototypeGetByteLength(view);
  const elementSize = viewByteLength / viewLength;
  const srcByteOffset = TypedArrayPrototypeGetByteOffset(view) +
                        start * elementSize;
  const srcByteLength = (end - start) * elementSize;

  return fromArrayLike(new Uint8Array(
    TypedArrayPrototypeGetBuffer(view),
    srcByteOffset,
    srcByteLength));
};

// Identical to the built-in %TypedArray%.of(), but avoids using the deprecated
// Buffer() constructor. Must use arrow function syntax to avoid automatically
// adding a `prototype` property and making the function a constructor.
//
// Refs: https://tc39.github.io/ecma262/#sec-%typedarray%.of
// Refs: https://esdiscuss.org/topic/isconstructor#content-11
const of = (...items: number[]): Buffer => {
  const len = items.length;
  const newObj = new FastBuffer(len); // In heap for small sizes
  for (let k = 0; k < len; k++)
    newObj[k] = items[k];
  return newObj;
};
Buffer.of = of;

ObjectSetPrototypeOf(Buffer, Uint8Array);

/**
 * Creates a new filled Buffer instance.
 * alloc(size[, fill[, encoding]])
 * @returns {FastBuffer}
 */
Buffer.alloc = function alloc(size: number, fill?: unknown, encoding?: AnyValue): Buffer {
  validateNumber(size, 'size', 0, kMaxLength);
  if (fill !== undefined && fill !== 0 && size > 0) {
    const buf = createUnsafeBuffer(size);
    return _fill(buf, fill, 0, buf.length, encoding);
  }
  return new FastBuffer(size);
};

/**
 * Equivalent to Buffer(num), by default creates a non-zero-filled Buffer
 * instance. If `--zero-fill-buffers` is set, will zero-fill the buffer.
 *
 * If `alignment` is given, the memory backing the returned buffer starts at an
 * address that is a multiple of `alignment`. See `Buffer.allocUnsafeSlow()`.
 * @param {number} size
 * @param {number} [alignment] A power of two, at most 2 ** 30
 * @returns {FastBuffer}
 */
Buffer.allocUnsafe = function allocUnsafe(size: number, alignment?: number): Buffer {
  validateNumber(size, 'size', 0, kMaxLength);
  if (alignment === undefined) {
    return allocate(size);
  }
  validateAlignment(size, alignment);
  return allocateAligned(size, alignment);
};

/**
 * By default creates a non-zero-filled Buffer instance that is not allocated
 * off the pre-initialized pool. If `--zero-fill-buffers` is set, will zero-fill
 * the buffer.
 *
 * If `alignment` is given, the memory backing the returned buffer starts at an
 * address that is a multiple of `alignment`, which is required by e.g. reads
 * and writes on file descriptors opened with `O_DIRECT`. Note that at least
 * `alignment` extra bytes are allocated to satisfy the request, and that the
 * returned buffer's `byteOffset` is therefore usually non-zero.
 * @param {number} size
 * @param {number} [alignment] A power of two, at most 2 ** 30
 * @returns {FastBuffer}
 */
Buffer.allocUnsafeSlow = function allocUnsafeSlow(size: number, alignment?: number): Buffer {
  validateNumber(size, 'size', 0, kMaxLength);
  if (alignment === undefined) {
    return createUnsafeBuffer(size);
  }
  validateAlignment(size, alignment);
  return createUnsafeAlignedBuffer(size, alignment);
};

function validateAlignment(size: number, alignment: unknown): asserts alignment is number {
  validateInteger(alignment, 'alignment', 1, kMaxAlignment);
  if ((alignment & (alignment - 1)) !== 0) {
    throw new ERR_INVALID_ARG_VALUE(
      'alignment', alignment, 'must be a power of two');
  }
  const padding = alignmentPadding(alignment);
  if (size > kMaxLength - padding) {
    throw new ERR_OUT_OF_RANGE(
      'size', `<= ${kMaxLength - padding}`, size);
  }
}

function allocate(size: number): Buffer {
  if (size <= 0) {
    return new FastBuffer();
  }
  if (size < (Buffer.poolSize >>> 1)) {
    if (size > (poolSize - poolState[3]))
      createPool();
    const b = new FastBuffer(allocPool, poolBase + poolState[3], size);
    poolState[3] += size;
    alignPool();
    return b;
  }
  return createUnsafeBuffer(size);
}

function allocateAligned(size: number, alignment: number): Buffer {
  if (size <= 0) {
    return new FastBuffer();
  }
  // The pool starts at a `kPoolAlignment` aligned address, so any alignment up
  // to that can be satisfied by padding the offset into the pool. Stricter
  // alignments need an allocation of their own.
  if (alignment > kPoolAlignment || size >= (Buffer.poolSize >>> 1)) {
    return createUnsafeAlignedBuffer(size, alignment);
  }
  poolState[3] = (poolState[3] + alignment - 1) & ~(alignment - 1);
  if (size > (poolSize - poolState[3]))
    createPool();
  const b = new FastBuffer(allocPool, poolBase + poolState[3], size);
  poolState[3] += size;
  alignPool();
  return b;
}

function fromStringFast(string: string, ops: EncodingOps): Buffer {
  const maxLength = Buffer.poolSize >>> 1;

  let length = string.length; // Min length

  if (length >= maxLength)
    return createFromString(string, ops);

  length *= 4; // Max length (4 bytes per character)

  if (length >= maxLength)
    length = ops.byteLength(string); // Actual length

  if (length >= maxLength)
    return createFromString(string, ops, length);

  if (length > (poolSize - poolState[3]))
    createPool();

  const actual = ops.write(allocBuffer, string, poolState[3], length);
  const b = new FastBuffer(allocPool, poolBase + poolState[3], actual);

  poolState[3] += actual;
  alignPool();
  return b;
}

function createFromString(string: string, ops: EncodingOps, length: number = ops.byteLength(string)): Buffer {
  const buf = Buffer.allocUnsafeSlow(length);
  const actual = ops.write(buf, string, 0, length);
  return actual < length ? new FastBuffer(buf.buffer, 0, actual) : buf;
}

function fromString(string: string, encoding: AnyValue): Buffer {
  let ops: EncodingOps | undefined;
  if (!encoding || encoding === 'utf8' || typeof encoding !== 'string') {
    ops = encodingOps.utf8;
  } else {
    ops = getEncodingOps(encoding);
    if (ops === undefined)
      throw new ERR_UNKNOWN_ENCODING(encoding);
  }

  return string.length === 0 ? new FastBuffer() : fromStringFast(string, ops);
}

function fromArrayBuffer(obj: ArrayBufferLike, byteOffset?: string | number, length?: number): Buffer {
  // Convert byteOffset to integer
  if (byteOffset === undefined) {
    byteOffset = 0;
  } else {
    byteOffset = +byteOffset;
    if (NumberIsNaN(byteOffset))
      byteOffset = 0;
  }

  const maxLength = obj.byteLength - byteOffset;

  if (maxLength < 0)
    throw new ERR_BUFFER_OUT_OF_BOUNDS('offset');

  if (length !== undefined) {
    // Convert length to non-negative integer.
    length = +length;
    if (length > 0) {
      if (length > maxLength)
        throw new ERR_BUFFER_OUT_OF_BOUNDS('length');
    } else {
      length = 0;
    }
  }

  return new FastBuffer(obj, byteOffset, length);
}

function fromArrayLike(obj: ArrayLike<number>): Buffer {
  const { length } = obj;
  if (length <= 0)
    return new FastBuffer();
  if (length < (Buffer.poolSize >>> 1)) {
    if (length > (poolSize - poolState[3]))
      createPool();
    const b = new FastBuffer(allocPool, poolBase + poolState[3], length);
    TypedArrayPrototypeSet(b, obj, 0);
    poolState[3] += length;
    alignPool();
    return b;
  }
  return new FastBuffer(obj);
}

// Vela: Node's `typeof obj.length === 'number'`, as a type guard.
function hasNumberLength(obj: BufferSourceObject): obj is ArrayLike<number> {
  return typeof obj.length === 'number';
}

function fromObject(obj: BufferSourceObject): Buffer | undefined {
  if (obj.length !== undefined || isAnyArrayBuffer(obj.buffer)) {
    if (!hasNumberLength(obj)) {
      return new FastBuffer();
    }
    return fromArrayLike(obj);
  }

  if (obj.type === 'Buffer' && ArrayIsArray(obj.data)) {
    return fromArrayLike(obj.data);
  }
}

// Static methods

Buffer.isBuffer = function isBuffer(b: unknown): b is Buffer {
  return b instanceof Buffer;
};

Buffer.compare = function compare(buf1: Uint8Array, buf2: Uint8Array): number {
  if (!isUint8Array(buf1)) {
    throw new ERR_INVALID_ARG_TYPE('buf1', ['Buffer', 'Uint8Array'], buf1);
  }

  if (!isUint8Array(buf2)) {
    throw new ERR_INVALID_ARG_TYPE('buf2', ['Buffer', 'Uint8Array'], buf2);
  }

  if (buf1 === buf2) {
    return 0;
  }

  return _compare(buf1, buf2);
};

Buffer.isEncoding = function isEncoding(encoding: unknown): boolean {
  return typeof encoding === 'string' && encoding.length !== 0 &&
         normalizeEncoding(encoding) !== undefined;
};
// Vela: Node's `Buffer[kIsEncodingSymbol] = Buffer.isEncoding`, as the [[Set]] it is.
ReflectSet(Buffer, kIsEncodingSymbol, Buffer.isEncoding);

Buffer.concat = function concat(list: readonly Uint8Array[], length?: number): Buffer {
  validateArray(list, 'list');

  if (list.length === 0)
    return new FastBuffer();

  if (length === undefined) {
    length = 0;
    for (let i = 0; i < list.length; i++) {
      const buf = list[i];
      if (!isUint8Array(buf)) {
        // TODO(BridgeAR): This should not be of type ERR_INVALID_ARG_TYPE.
        // Instead, find the proper error code for this.
        throw new ERR_INVALID_ARG_TYPE(
          `list[${i}]`, ['Buffer', 'Uint8Array'], buf);
      }
      length += TypedArrayPrototypeGetByteLength(buf);
    }

    const buffer = allocate(length);
    let pos = 0;
    for (let i = 0; i < list.length; i++) {
      const buf = list[i];
      const bufLength = TypedArrayPrototypeGetByteLength(buf);
      TypedArrayPrototypeSet(buffer, buf, pos);
      pos += bufLength;
    }

    if (pos < length) {
      TypedArrayPrototypeFill(buffer, 0, pos, length);
    }
    return buffer;
  }

  validateOffset(length, 'length');
  for (let i = 0; i < list.length; i++) {
    if (!isUint8Array(list[i])) {
      // TODO(BridgeAR): This should not be of type ERR_INVALID_ARG_TYPE.
      // Instead, find the proper error code for this.
      throw new ERR_INVALID_ARG_TYPE(
        `list[${i}]`, ['Buffer', 'Uint8Array'], list[i]);
    }
  }

  const buffer = allocate(length);
  let pos = 0;
  for (let i = 0; i < list.length; i++) {
    const buf = list[i];
    const bufLength = TypedArrayPrototypeGetByteLength(buf);
    if (pos + bufLength > length) {
      TypedArrayPrototypeSet(buffer,
                             TypedArrayPrototypeSubarray(buf, 0, length - pos),
                             pos);
      pos = length;
      break;
    }
    TypedArrayPrototypeSet(buffer, buf, pos);
    pos += bufLength;
  }

  // Note: `length` is always equal to `buffer.length` at this point
  if (pos < length) {
    // Zero-fill the remaining bytes if the specified `length` was more than
    // the actual total length, i.e. if we have some remaining allocated bytes
    // there were not initialized.
    TypedArrayPrototypeFill(buffer, 0, pos, length);
  }

  return buffer;
};

function base64ByteLength(str: string, bytes: number): number {
  // Handle padding
  if (StringPrototypeCharCodeAt(str, bytes - 1) === 0x3D)
    bytes--;
  if (bytes > 1 && StringPrototypeCharCodeAt(str, bytes - 1) === 0x3D)
    bytes--;

  // Base64 ratio: 3/4
  return (bytes * 3) >>> 2;
}

const encodingOps: Record<'utf8' | 'ucs2' | 'utf16le' | 'latin1' | 'ascii' | 'base64' | 'base64url' | 'hex',
                         EncodingOps> = {
  utf8: {
    encoding: 'utf8',
    encodingVal: encodingsMap.utf8,
    byteLength: byteLengthUtf8,
    write: utf8Write,
    slice: utf8Slice,
    indexOf: (buf, val, byteOffset, dir, end) =>
      indexOfString(buf, val, byteOffset, encodingsMap.utf8, dir, end),
  },
  ucs2: {
    encoding: 'ucs2',
    encodingVal: encodingsMap.utf16le,
    byteLength: (string) => string.length * 2,
    write: ucs2Write,
    slice: ucs2Slice,
    indexOf: (buf, val, byteOffset, dir, end) =>
      indexOfString(buf, val, byteOffset, encodingsMap.utf16le, dir, end),
  },
  utf16le: {
    encoding: 'utf16le',
    encodingVal: encodingsMap.utf16le,
    byteLength: (string) => string.length * 2,
    write: ucs2Write,
    slice: ucs2Slice,
    indexOf: (buf, val, byteOffset, dir, end) =>
      indexOfString(buf, val, byteOffset, encodingsMap.utf16le, dir, end),
  },
  latin1: {
    encoding: 'latin1',
    encodingVal: encodingsMap.latin1,
    byteLength: (string) => string.length,
    write: latin1Write,
    slice: latin1Slice,
    indexOf: (buf, val, byteOffset, dir, end) =>
      indexOfString(buf, val, byteOffset, encodingsMap.latin1, dir, end),
  },
  ascii: {
    encoding: 'ascii',
    encodingVal: encodingsMap.ascii,
    byteLength: (string) => string.length,
    write: asciiWrite,
    slice: asciiSlice,
    indexOf: (buf, val, byteOffset, dir, end) =>
      indexOfBuffer(buf,
                    fromStringFast(val, encodingOps.ascii),
                    byteOffset,
                    encodingsMap.ascii,
                    dir,
                    end),
  },
  base64: {
    encoding: 'base64',
    encodingVal: encodingsMap.base64,
    byteLength: (string) => base64ByteLength(string, string.length),
    write: base64Write,
    slice: base64Slice,
    indexOf: (buf, val, byteOffset, dir, end) =>
      indexOfBuffer(buf,
                    fromStringFast(val, encodingOps.base64),
                    byteOffset,
                    encodingsMap.base64,
                    dir,
                    end),
  },
  base64url: {
    encoding: 'base64url',
    encodingVal: encodingsMap.base64url,
    byteLength: (string) => base64ByteLength(string, string.length),
    write: base64urlWrite,
    slice: base64urlSlice,
    indexOf: (buf, val, byteOffset, dir, end) =>
      indexOfBuffer(buf,
                    fromStringFast(val, encodingOps.base64url),
                    byteOffset,
                    encodingsMap.base64url,
                    dir,
                    end),
  },
  hex: {
    encoding: 'hex',
    encodingVal: encodingsMap.hex,
    byteLength: (string) => string.length >>> 1,
    write: hexWrite,
    slice: hexSlice,
    indexOf: (buf, val, byteOffset, dir, end) =>
      indexOfBuffer(buf,
                    fromStringFast(val, encodingOps.hex),
                    byteOffset,
                    encodingsMap.hex,
                    dir,
                    end),
  },
};
function getEncodingOps(encoding: AnyValue): EncodingOps | undefined {
  // Vela: Node's `encoding += ''`, kept in a string of its own.
  let name: string = encoding + '';
  switch (name.length) {
    case 4:
      if (name === 'utf8') return encodingOps.utf8;
      if (name === 'ucs2') return encodingOps.ucs2;
      name = StringPrototypeToLowerCase(name);
      if (name === 'utf8') return encodingOps.utf8;
      if (name === 'ucs2') return encodingOps.ucs2;
      break;
    case 5:
      if (name === 'utf-8') return encodingOps.utf8;
      if (name === 'ascii') return encodingOps.ascii;
      if (name === 'ucs-2') return encodingOps.ucs2;
      name = StringPrototypeToLowerCase(name);
      if (name === 'utf-8') return encodingOps.utf8;
      if (name === 'ascii') return encodingOps.ascii;
      if (name === 'ucs-2') return encodingOps.ucs2;
      break;
    case 7:
      if (name === 'utf16le' ||
          StringPrototypeToLowerCase(name) === 'utf16le')
        return encodingOps.utf16le;
      break;
    case 8:
      if (name === 'utf-16le' ||
          StringPrototypeToLowerCase(name) === 'utf-16le')
        return encodingOps.utf16le;
      break;
    case 6:
      if (name === 'latin1' || name === 'binary')
        return encodingOps.latin1;
      if (name === 'base64') return encodingOps.base64;
      name = StringPrototypeToLowerCase(name);
      if (name === 'latin1' || name === 'binary')
        return encodingOps.latin1;
      if (name === 'base64') return encodingOps.base64;
      break;
    case 3:
      if (name === 'hex' || StringPrototypeToLowerCase(name) === 'hex')
        return encodingOps.hex;
      break;
    case 9:
      if (name === 'base64url' ||
          StringPrototypeToLowerCase(name) === 'base64url')
        return encodingOps.base64url;
      break;
  }
}

function byteLength(string: string | ArrayBufferView | ArrayBufferLike, encoding?: AnyValue): number {
  if (typeof string !== 'string') {
    if (isArrayBufferView(string) || isAnyArrayBuffer(string)) {
      return string.byteLength;
    }

    throw new ERR_INVALID_ARG_TYPE(
      'string', ['string', 'Buffer', 'ArrayBuffer'], string,
    );
  }

  const len = string.length;
  if (len === 0)
    return 0;

  if (!encoding || encoding === 'utf8') {
    return byteLengthUtf8(string);
  }

  if (encoding === 'ascii') {
    return len;
  }

  const ops = getEncodingOps(encoding);
  if (ops === undefined) {
    // TODO (ronag): Makes more sense to throw here.
    // throw new ERR_UNKNOWN_ENCODING(encoding);
    return byteLengthUtf8(string);
  }

  return ops.byteLength(string);
}

Buffer.byteLength = byteLength;
Buffer.stringLength = stringLength;

// For backwards compatibility.
ObjectDefineProperty(Buffer.prototype, 'parent', {
  __proto__: null,
  enumerable: true,
  get(this: unknown): ArrayBufferLike | undefined {
    if (!(this instanceof Buffer))
      return undefined;
    return this.buffer;
  },
});
ObjectDefineProperty(Buffer.prototype, 'offset', {
  __proto__: null,
  enumerable: true,
  get(this: unknown): number | undefined {
    if (!(this instanceof Buffer))
      return undefined;
    return this.byteOffset;
  },
});

Buffer.prototype.copy =
  function copy(target, targetStart, sourceStart, sourceEnd) {
    return copyImpl(this, target, targetStart, sourceStart, sourceEnd);
  };

// No need to verify that "buf.length <= MAX_UINT32" since it's a read-only
// property of a typed array.
// This behaves neither like String nor Uint8Array in that we set start/end
// to their upper/lower bounds if the value passed is out of range.
Buffer.prototype.toString = function toString(this: Buffer, encoding: AnyValue, start: number, end: number): string {
  if (arguments.length === 0) {
    return utf8Slice(this, 0, this.length);
  }

  const bufferLength = TypedArrayPrototypeGetLength(this);

  if (start <= 0)
    start = 0;
  else if (start >= bufferLength)
    return '';
  else
    start = MathTrunc(start) || 0;

  if (end === undefined || end > bufferLength)
    end = bufferLength;
  else
    end = MathTrunc(end) || 0;

  if (end <= start)
    return '';

  if (encoding === undefined)
    return utf8Slice(this, start, end);

  const ops = getEncodingOps(encoding);
  if (ops === undefined)
    throw new ERR_UNKNOWN_ENCODING(encoding);

  return ops.slice(this, start, end);
};

Buffer.prototype.equals = function equals(otherBuffer) {
  if (!isUint8Array(otherBuffer)) {
    throw new ERR_INVALID_ARG_TYPE(
      'otherBuffer', ['Buffer', 'Uint8Array'], otherBuffer);
  }

  if (this === otherBuffer)
    return true;
  const len = TypedArrayPrototypeGetByteLength(this);
  if (len !== TypedArrayPrototypeGetByteLength(otherBuffer))
    return false;

  return len === 0 || _compare(this, otherBuffer) === 0;
};

internalBinding('vela_loop').setBufferDirects(
  Buffer.prototype.equals,
  Buffer.prototype.copy,
  Buffer.concat,
  Buffer,
  FastBuffer,
  FastBuffer.prototype,
  poolState,
);

let INSPECT_MAX_BYTES = 50;
// Override how buffers are presented by util.inspect().
Buffer.prototype[customInspectSymbol] = function inspect(recurseTimes, ctx) {
  const max = INSPECT_MAX_BYTES;
  const actualMax = MathMin(max, this.length);
  const remaining = this.length - max;
  let str = StringPrototypeTrim(RegExpPrototypeSymbolReplace(
    /(.{2})/g, hexSlice(this, 0, actualMax), '$1 '));
  if (remaining > 0)
    str += ` ... ${remaining} more byte${remaining > 1 ? 's' : ''}`;
  // Inspect special properties as well, if possible.
  if (ctx) {
    let extras = false;
    const filter = ctx.showHidden ? ALL_PROPERTIES : ONLY_ENUMERABLE;
    const obj: Record<PropertyKey, unknown> = { __proto__: null };
    ArrayPrototypeForEach(getOwnNonIndexProperties(this, filter),
                          (key) => {
                            extras = true;
                            // Vela: Node's `this[key]`.
                            obj[key] = ReflectGet(this, key);
                          });
    if (extras) {
      if (this.length !== 0)
        str += ', ';
      // '[Object: null prototype] {'.length === 26
      // This is guarded with a test.
      str += StringPrototypeSlice(utilInspect(obj, {
        ...ctx,
        breakLength: Infinity,
        compact: true,
      }), 27, -2);
    }
  }
  let constructorName = 'Buffer';
  try {
    const { constructor } = this;
    if (typeof constructor === 'function' && ObjectPrototypeHasOwnProperty(constructor, 'name')) {
      constructorName = constructor.name;
    }
  } catch { /* Ignore error and use default name */ }
  return `<${constructorName} ${str}>`;
};
Buffer.prototype.inspect = Buffer.prototype[customInspectSymbol];

Buffer.prototype.compare = function compare(target,
                                            targetStart,
                                            targetEnd,
                                            sourceStart,
                                            sourceEnd) {
  if (!isUint8Array(target)) {
    throw new ERR_INVALID_ARG_TYPE('target', ['Buffer', 'Uint8Array'], target);
  }
  if (arguments.length === 1)
    return _compare(this, target);

  if (targetStart === undefined)
    targetStart = 0;
  else
    validateOffset(targetStart, 'targetStart');

  if (targetEnd === undefined)
    targetEnd = target.length;
  else
    validateOffset(targetEnd, 'targetEnd', 0, target.length);

  if (sourceStart === undefined)
    sourceStart = 0;
  else
    validateOffset(sourceStart, 'sourceStart');

  if (sourceEnd === undefined)
    sourceEnd = this.length;
  else
    validateOffset(sourceEnd, 'sourceEnd', 0, this.length);

  if (sourceStart >= sourceEnd)
    return (targetStart >= targetEnd ? 0 : -1);
  if (targetStart >= targetEnd)
    return 1;

  return compareOffset(this, target, targetStart, sourceStart, targetEnd,
                       sourceEnd);
};

// Finds either the first index of `val` in `buffer` at offset >= `byteOffset`,
// OR the last index of `val` in `buffer` at offset <= `byteOffset`.
//
// Arguments:
// - buffer - a Buffer to search
// - val - a string, Buffer, or number
// - byteOffset - an index into `buffer`; will be clamped to an int32
// - end - absolute exclusive end of the search range
// - encoding - an optional encoding, relevant if val is a string
// - dir - true for indexOf, false for lastIndexOf
function bidirectionalIndexOf(buffer: Uint8Array, val: unknown, byteOffset: number | string | undefined,
                              end: unknown, encoding: AnyValue, dir: boolean): number {
  validateBuffer(buffer);

  if (typeof byteOffset === 'string') {
    encoding = byteOffset;
    byteOffset = undefined;
  // Vela: undefined compares false to either bound, and is NaN as a number, as it says.
  } else if (byteOffset !== undefined && byteOffset > 0x7fffffff) {
    byteOffset = 0x7fffffff;
  } else if (byteOffset !== undefined && byteOffset < -0x80000000) {
    byteOffset = -0x80000000;
  }
  // Coerce to Number. Values like null and [] become 0.
  byteOffset = byteOffset === undefined ? NaN : +byteOffset;
  // If the offset is undefined, "foo", {}, coerces to NaN, search whole buffer.
  if (NumberIsNaN(byteOffset)) {
    byteOffset = dir ? 0 : (buffer.length || buffer.byteLength);
  }
  dir = !!dir;  // Cast to bool.

  if (typeof val === 'number')
    return indexOfNumber(buffer, val >>> 0, byteOffset, dir, end);

  let ops;
  if (encoding === undefined)
    ops = encodingOps.utf8;
  else
    ops = getEncodingOps(encoding);

  if (typeof val === 'string') {
    if (ops === undefined)
      throw new ERR_UNKNOWN_ENCODING(encoding);
    return ops.indexOf(buffer, val, byteOffset, dir, end);
  }

  if (isUint8Array(val)) {
    const encodingVal =
      (ops === undefined ? encodingsMap.utf8 : ops.encodingVal);
    return indexOfBuffer(buffer, val, byteOffset, encodingVal, dir, end);
  }

  throw new ERR_INVALID_ARG_TYPE(
    'value', ['number', 'string', 'Buffer', 'Uint8Array'], val,
  );
}

Buffer.prototype.indexOf = function indexOf(val, offset, end, encoding) {
  if (typeof end === 'string') {
    encoding = end;
    end = this.length;
  } else if (end === undefined) {
    end = this.length;
  }
  return bidirectionalIndexOf(this, val, offset, end, encoding, true);
};

Buffer.prototype.lastIndexOf = function lastIndexOf(val, offset, end, encoding) {
  if (typeof end === 'string') {
    encoding = end;
    end = this.length;
  } else if (end === undefined) {
    end = this.length;
  }
  return bidirectionalIndexOf(this, val, offset, end, encoding, false);
};

Buffer.prototype.includes = function includes(val, offset, end, encoding) {
  if (typeof end === 'string') {
    encoding = end;
    end = this.length;
  } else if (end === undefined) {
    end = this.length;
  }
  return bidirectionalIndexOf(this, val, offset, end, encoding, true) !== -1;
};

// Usage:
//    buffer.fill(number[, offset[, end]])
//    buffer.fill(buffer[, offset[, end]])
//    buffer.fill(string[, offset[, end]][, encoding])
Buffer.prototype.fill = function fill(value, offset, end, encoding) {
  return _fill(this, value, offset, end, encoding);
};

function _fill(buf: Buffer, value: unknown, offset: number | string | undefined, end: number | string | undefined,
               encoding: AnyValue): Buffer {
  if (typeof value === 'string') {
    if (offset === undefined || typeof offset === 'string') {
      encoding = offset;
      offset = 0;
      end = buf.length;
    } else if (typeof end === 'string') {
      encoding = end;
      end = buf.length;
    }

    const normalizedEncoding = normalizeEncoding(encoding);
    if (normalizedEncoding === undefined) {
      validateString(encoding, 'encoding');
      throw new ERR_UNKNOWN_ENCODING(encoding);
    }

    if (value.length === 0) {
      // If value === '' default to zero.
      value = 0;
    } else if (value.length === 1) {
      // Fast path: If `value` fits into a single byte, use that numeric value.
      // ASCII shares this branch with utf8 since code < 128 covers the full
      // ASCII range; anything outside falls through to C++ bindingFill.
      if (normalizedEncoding === 'utf8' || normalizedEncoding === 'ascii') {
        const code = StringPrototypeCharCodeAt(value, 0);
        if (code < 128) {
          value = code;
        }
      } else if (normalizedEncoding === 'latin1') {
        value = StringPrototypeCharCodeAt(value, 0);
      }
    }
  } else {
    encoding = undefined;
  }

  if (offset === undefined) {
    offset = 0;
    end = buf.length;
  } else {
    validateOffset(offset, 'offset');
    // Invalid ranges are not set to a default, so can range check early.
    if (end === undefined) {
      end = buf.length;
    } else {
      validateOffset(end, 'end', 0, buf.length);
    }
    if (offset >= end)
      return buf;
  }


  if (typeof value === 'number') {
    // OOB check
    const byteLen = TypedArrayPrototypeGetByteLength(buf);
    const fillLength = end - offset;
    if (offset > end || fillLength + offset > byteLen)
      throw new ERR_BUFFER_OUT_OF_BOUNDS();

    TypedArrayPrototypeFill(buf, value, offset, end);
  } else {
    const res = bindingFill(buf, value, offset, end, encoding);
    if (res < 0) {
      if (res === -1)
        throw new ERR_INVALID_ARG_VALUE('value', value);
      throw new ERR_BUFFER_OUT_OF_BOUNDS();
    }
  }

  return buf;
}

Buffer.prototype.write = function write(string, offset, length, encoding) {
  const bufferLength = TypedArrayPrototypeGetLength(this);
  // Buffer#write(string);
  if (offset === undefined) {
    return utf8Write(this, string, 0, bufferLength);
  }
  // Buffer#write(string, encoding)
  if (length === undefined && typeof offset === 'string') {
    encoding = offset;
    length = bufferLength;
    offset = 0;

  // Buffer#write(string, offset[, length][, encoding])
  } else {
    validateOffset(offset, 'offset', 0, bufferLength);

    const remaining = bufferLength - offset;

    if (length === undefined) {
      length = remaining;
    } else if (typeof length === 'string') {
      encoding = length;
      length = remaining;
    } else {
      validateOffset(length, 'length', 0, bufferLength);
      if (length > remaining)
        length = remaining;
    }
  }

  if (!encoding || encoding === 'utf8')
    return utf8Write(this, string, offset, length);
  if (encoding === 'ascii')
    return asciiWrite(this, string, offset, length);

  const ops = getEncodingOps(encoding);
  if (ops === undefined)
    throw new ERR_UNKNOWN_ENCODING(encoding);
  return ops.write(this, string, offset, length);
};

Buffer.prototype.toJSON = function toJSON() {
  const bufferLength = TypedArrayPrototypeGetLength(this);
  if (bufferLength > 0) {
    const data = new Array(bufferLength);
    for (let i = 0; i < bufferLength; ++i)
      data[i] = this[i];
    return { type: 'Buffer', data };
  }
  return { type: 'Buffer', data: [] };
};

function adjustOffset(offset: number, length: number): number {
  // Use Math.trunc() to convert offset to an integer value that can be larger
  // than an Int32. Hence, don't use offset | 0 or similar techniques.
  offset = MathTrunc(offset);
  if (offset === 0) {
    return 0;
  }
  if (offset < 0) {
    offset += length;
    return offset > 0 ? offset : 0;
  }
  if (offset < length) {
    return offset;
  }
  return NumberIsNaN(offset) ? 0 : length;
}

Buffer.prototype.subarray = function subarray(this: Buffer, start: number, end: number): Buffer {
  const srcLength = TypedArrayPrototypeGetLength(this);
  start = adjustOffset(start, srcLength);
  end = end !== undefined ? adjustOffset(end, srcLength) : srcLength;
  const newLength = end > start ? end - start : 0;
  return new FastBuffer(this.buffer, this.byteOffset + start, newLength);
};

Buffer.prototype.slice = function slice(this: Buffer, start?: number, end?: number): Buffer {
  return this.subarray(start, end);
};

function swap(b: Uint8Array, n: number, m: number): void {
  const i = b[n];
  b[n] = b[m];
  b[m] = i;
}

Buffer.prototype.swap16 = function swap16() {
  // Ref: https://github.com/nodejs/node/pull/61871#discussion_r2889557696
  // For Buffer.length <= 32, it's generally faster to
  // do the swap in javascript. For larger buffers,
  // dropping down to the native code is faster.
  const len = TypedArrayPrototypeGetLength(this);
  if (len % 2 !== 0)
    throw new ERR_INVALID_BUFFER_SIZE('16-bits');
  if (len <= 32) {
    for (let i = 0; i < len; i += 2)
      swap(this, i, i + 1);
    return this;
  }
  _swap16(this);
  return this;
};

Buffer.prototype.swap32 = function swap32() {
  // Ref: https://github.com/nodejs/node/pull/61871#discussion_r2889557696
  // For Buffer.length <= 32, it's generally faster to
  // do the swap in javascript. For larger buffers,
  // dropping down to the native code is faster.
  const len = TypedArrayPrototypeGetLength(this);
  if (len % 4 !== 0)
    throw new ERR_INVALID_BUFFER_SIZE('32-bits');
  if (len <= 32) {
    for (let i = 0; i < len; i += 4) {
      swap(this, i, i + 3);
      swap(this, i + 1, i + 2);
    }
    return this;
  }
  _swap32(this);
  return this;
};

Buffer.prototype.swap64 = function swap64() {
  // Ref: https://github.com/nodejs/node/pull/61871#discussion_r2889557696
  // For Buffer.length < 48, it's generally faster to
  // do the swap in javascript. For larger buffers,
  // dropping down to the native code is faster.
  // Threshold differs from swap16/swap32 (<=32) because swap64's
  // crossover is between 40 and 48 (native wins at 48, loses at 40).
  const len = TypedArrayPrototypeGetLength(this);
  if (len % 8 !== 0)
    throw new ERR_INVALID_BUFFER_SIZE('64-bits');
  if (len < 48) {
    for (let i = 0; i < len; i += 8) {
      swap(this, i, i + 7);
      swap(this, i + 1, i + 6);
      swap(this, i + 2, i + 5);
      swap(this, i + 3, i + 4);
    }
    return this;
  }
  _swap64(this);
  return this;
};

Buffer.prototype.toLocaleString = Buffer.prototype.toString;

// Vela: Node's comes from ICU (`internalBinding('icu').transcode`), which Vela has not.
// eslint-disable-next-line no-unused-vars
function transcode(source: unknown, fromEncoding: unknown, toEncoding: unknown): Buffer {
  throw new ERR_METHOD_NOT_IMPLEMENTED('transcode()');
}

function btoa(input: unknown): string {
  // The implementation here has not been performance optimized in any way and
  // should not be.
  // Refs: https://github.com/nodejs/node/pull/38433#issuecomment-828426932
  if (arguments.length === 0) {
    throw new ERR_MISSING_ARGS('input');
  }
  const result = _btoa(`${input}`);
  if (result === -1) {
    throw lazyDOMException('Invalid character', 'InvalidCharacterError');
  }
  return result;
}

function atob(input: unknown): string {
  if (arguments.length === 0) {
    throw new ERR_MISSING_ARGS('input');
  }

  const result = _atob(`${input}`);

  switch (result) {
    case -2: // Invalid character
      throw lazyDOMException('Invalid character', 'InvalidCharacterError');
    case -1: // Single character remained
      throw lazyDOMException(
        'The string to be decoded is not correctly encoded.',
        'InvalidCharacterError');
    case -3:
      assert.fail('Unrecognized simdutf error');
      break;
    default:
      return result;
  }
}

function isUtf8(input: unknown): boolean {
  if (isTypedArray(input) || isAnyArrayBuffer(input)) {
    return bindingIsUtf8(input);
  }

  throw new ERR_INVALID_ARG_TYPE('input', ['ArrayBuffer', 'Buffer', 'TypedArray'], input);
}

function isAscii(input: unknown): boolean {
  if (isTypedArray(input) || isAnyArrayBuffer(input)) {
    return bindingIsAscii(input);
  }

  throw new ERR_INVALID_ARG_TYPE('input', ['ArrayBuffer', 'Buffer', 'TypedArray'], input);
}

/**
 * Returns true if every UTF-16 code unit of `input` is <= 0xFF, i.e. `input`
 * can be losslessly encoded as 'latin1'.
 * @param {string} input
 * @returns {boolean}
 */
function isLatin1(input: string): boolean {
  validateString(input, 'input');
  return bindingIsLatin1(input);
}

function stringLength(input: unknown, encoding: unknown = 'utf8'): number {
  if (!isTypedArray(input) && !isAnyArrayBuffer(input)) {
    throw new ERR_INVALID_ARG_TYPE('input', ['ArrayBuffer', 'Buffer', 'TypedArray'], input);
  }
  validateString(encoding, 'encoding');
  const ops = getEncodingOps(encoding);
  if (ops === undefined) {
    throw new ERR_UNKNOWN_ENCODING(encoding);
  }
  const length = input.byteLength;
  switch (ops.encodingVal) {
    case encodingsMap.utf8:
      return length === 0 ? 0 : bindingStringLengthUtf8(input);
    case encodingsMap.utf16le:
      return MathFloor(length / 2);
    case encodingsMap.hex:
      return length * 2;
    case encodingsMap.base64:
      return MathCeil(length / 3) * 4;
    case encodingsMap.base64url:
      return MathCeil(length * 4 / 3);
    default:  // latin1, ascii
      return length;
  }
}

function resolveObjectURL(url: unknown): Blob | undefined {
  return require('node:internal/url').resolveObjectURL(url);
}

const bufferModule = {
  Buffer,
  transcode,
  isUtf8,
  isAscii,
  isLatin1,

  // Legacy
  kMaxLength,
  kStringMaxLength,
  btoa,
  atob,
};

// Node 22 lib/buffer.js. SlowBuffer was removed in Node 25.
function SlowBuffer(size: number): Buffer {
  validateNumber(size, 'size', 0, kMaxLength);
  return createUnsafeBuffer(size);
}
if (__vela_node_version < 250000) {
  ObjectDefineProperty(bufferModule, 'SlowBuffer', {
    __proto__: null, value: SlowBuffer, writable: true, enumerable: true, configurable: true,
  });
}

ObjectDefineProperties(bufferModule, {
  constants: {
    __proto__: null,
    configurable: false,
    enumerable: true,
    value: constants,
  },
  INSPECT_MAX_BYTES: {
    __proto__: null,
    configurable: true,
    enumerable: true,
    get(): number { return INSPECT_MAX_BYTES; },
    set(val: number) {
      validateNumber(val, 'INSPECT_MAX_BYTES', 0);
      INSPECT_MAX_BYTES = val;
    },
  },
  Blob: { __proto__: null, configurable: true, enumerable: true, writable: true, value: Blob },
  resolveObjectURL: { __proto__: null, configurable: true, enumerable: true, writable: true, value: resolveObjectURL },
  File: { __proto__: null, configurable: true, enumerable: true, writable: true, value: File },
});

/** `require('buffer')`: the module's object, with the properties defined above. */
type BufferModule = typeof bufferModule & {
  readonly constants: typeof constants;
  INSPECT_MAX_BYTES: number;
  readonly Blob: typeof Blob;
  readonly resolveObjectURL: typeof resolveObjectURL;
  readonly File: typeof File;
};
const exported: BufferModule = bufferModule as BufferModule;

// Vela: Node's ES module facade for a built-in, written out: `module.exports` as the
// default and `"module.exports"` export, and each of its properties by name.
export default exported;
export { exported as 'module.exports' };
export {
  Buffer,
  transcode,
  isUtf8,
  isAscii,
  isLatin1,
  kMaxLength,
  kStringMaxLength,
  btoa,
  atob,
  constants,
  Blob,
  resolveObjectURL,
  File,
};
export type { Buffer as BufferType, BufferConstructor };
// `INSPECT_MAX_BYTES` as Node's facade exports it: its value when the module loaded.
export const INSPECT_MAX_BYTES_EXPORT: number = exported.INSPECT_MAX_BYTES;
