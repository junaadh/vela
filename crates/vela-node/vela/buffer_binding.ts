// Vela's own: Node's `internalBinding('buffer')` (src/node_buffer.cc) as node:buffer and
// node:internal/buffer use it. The byte work is the host's (`vela:node/buffer`, in Rust);
// what Node's C++ checks before doing it, and the errors it throws then, are here: an
// argument that is not a view or a string, an index that is negative or past the end
// ("Index out of range"), a string longer than V8 makes. Node's C++ reads any view (or,
// for some, an ArrayBuffer); the host reads a Uint8Array, so others are viewed as one.

import { encodingsMap, normalizeEncoding } from 'node:internal/util';
import { isArrayBuffer, isArrayBufferView, isUint8Array } from 'node:internal/util/types';
import * as host from 'vela:node/buffer';

const {
  ArrayBufferPrototypeGetDetached,
  MathTrunc,
  NumberIsNaN,
  ObjectAssign,
  TypedArrayPrototypeFill,
  Uint8Array,
  ArrayBuffer,
  Error,
  Number,
  RangeError,
  TypeError,
} = primordials;

/** An error as Node's C++ makes one (src/node_errors.h): its class, with `code` set. */
interface NativeError extends Error {
  code: string;
}

/** The constructors of the errors Node's C++ throws. */
type NativeErrorClass = ErrorConstructor | TypeErrorConstructor | RangeErrorConstructor;

function nativeError(Base: NativeErrorClass, code: string, message: string): NativeError {
  return ObjectAssign(new Base(message), { code });
}

// V8's `v8::TypedArray::kMaxByteLength`. Strings stop at the VM's `MAX_STR_LEN`
// (`(1 << 29) - 24` units): `Buffer.constants.MAX_STRING_LENGTH` is that limit.
const kMaxLength = 2 ** 53 - 1;
const kStringMaxLength = (1 << 29) - 24;

const UTF8 = encodingsMap.utf8;

/** The bytes `view` covers (or all of `buffer`), as a Uint8Array the host reads. */
function bytesOf(view: ArrayBufferView | ArrayBufferLike): Uint8Array {
  if (isUint8Array(view)) return view;
  if (isArrayBufferView(view)) return new Uint8Array(view.buffer, view.byteOffset, view.byteLength);
  return new Uint8Array(view);
}

// THROW_AND_RETURN_UNLESS_BUFFER: any view.
function viewOf(value: unknown): Uint8Array {
  if (!isArrayBufferView(value)) {
    throw nativeError(TypeError, 'ERR_INVALID_ARG_TYPE', 'argument must be a buffer');
  }
  return bytesOf(value);
}

// V8's `Value::IntegerValue`: ToNumber (a BigInt or Symbol throws), truncated, NaN as 0.
function integerValue(value: unknown): number {
  if (typeof value === 'bigint') {
    throw new TypeError('Cannot convert a BigInt value to a number');
  }
  const number = MathTrunc(Number(value));
  return NumberIsNaN(number) ? 0 : number;
}

// Node's ParseArrayIndex with THROW_AND_RETURN_IF_OOB: `fallback` for undefined.
function parseArrayIndex(value: unknown, fallback: number): number {
  if (value === undefined) return fallback;
  const index = integerValue(value);
  if (index < 0) {
    throw nativeError(RangeError, 'ERR_OUT_OF_RANGE', 'Index out of range');
  }
  return index;
}

function stringTooLong(): NativeError {
  return nativeError(Error, 'ERR_STRING_TOO_LONG',
                     `Cannot create a string longer than 0x${kStringMaxLength.toString(16)} characters`);
}

// Node's StringSlice: the string `slice` makes of `buf[start, end)`, too long when
// `lengthOf` the bytes passes V8's limit. The host makes it at once when no argument has to
// be converted or refused, and else gives undefined: then this is asked.
function checkedSlice(slice: (buf: unknown, start: unknown, end: unknown) => string | undefined,
                      lengthOf: (bytes: number) => number, buf: unknown, start: unknown, end: unknown): string {
  const bytes = viewOf(buf);
  const length = bytes.byteLength;
  if (length === 0) return '';
  const from = parseArrayIndex(start, 0);
  const to = parseArrayIndex(end, length);
  if (to <= from) return '';
  if (to > length) {
    throw nativeError(RangeError, 'ERR_OUT_OF_RANGE', 'Index out of range');
  }
  if (lengthOf(to - from) > kStringMaxLength) throw stringTooLong();
  const string = slice(bytes, from, to);
  if (string === undefined) throw stringTooLong();
  return string;
}

const sameLength = (bytes: number): number => bytes;
const ucs2Length = (bytes: number): number => MathTrunc(bytes / 2);
const hexLength = (bytes: number): number => bytes * 2;
const base64Length = (bytes: number): number => MathTrunc((bytes + 2) / 3) * 4;
const base64urlLength = (bytes: number): number => MathTrunc((bytes * 4 + 2) / 3);

function asciiSlice(buf: unknown, start?: unknown, end?: unknown): string {
  return host.asciiSlice(buf, start, end) ?? checkedSlice(host.asciiSlice, sameLength, buf, start, end);
}

function latin1Slice(buf: unknown, start?: unknown, end?: unknown): string {
  return host.latin1Slice(buf, start, end) ?? checkedSlice(host.latin1Slice, sameLength, buf, start, end);
}

// UTF-8 decodes to at most as many units as it has bytes. The byte length is the
// upper bound, so a buffer past the string limit throws before the VM rejects it.
function utf8Slice(buf: unknown, start?: unknown, end?: unknown): string {
  return host.utf8Slice(buf, start, end) ?? checkedSlice(host.utf8Slice, sameLength, buf, start, end);
}

function ucs2Slice(buf: unknown, start?: unknown, end?: unknown): string {
  return host.ucs2Slice(buf, start, end) ?? checkedSlice(host.ucs2Slice, ucs2Length, buf, start, end);
}

function hexSlice(buf: unknown, start?: unknown, end?: unknown): string {
  return host.hexSlice(buf, start, end) ?? checkedSlice(host.hexSlice, hexLength, buf, start, end);
}

function base64Slice(buf: unknown, start?: unknown, end?: unknown): string {
  return host.base64Slice(buf, start, end) ?? checkedSlice(host.base64Slice, base64Length, buf, start, end);
}

function base64urlSlice(buf: unknown, start?: unknown, end?: unknown): string {
  return host.base64urlSlice(buf, start, end) ?? checkedSlice(host.base64urlSlice, base64urlLength, buf, start, end);
}

/** A write function, as Node's `SlowWriteString<encoding>`. */
type Write = (buf: unknown, string: unknown, offset?: unknown, length?: unknown) => number;

// Node's SlowWriteString: `string` encoded into `buf` from `offset`, at most `length`
// bytes (and no further than the end): the count written.
function makeWrite(encoding: number): Write {
  return function(buf, string, offset, length) {
    const written = host.write(buf, string, offset, length, encoding);
    if (written >= 0) return written;
    const bytes = viewOf(buf);
    if (typeof string !== 'string') {
      throw nativeError(TypeError, 'ERR_INVALID_ARG_TYPE', 'argument must be a string');
    }
    const byteLength = bytes.byteLength;
    const start = parseArrayIndex(offset, 0);
    if (start > byteLength) {
      throw nativeError(RangeError, 'ERR_BUFFER_OUT_OF_BOUNDS', '"offset" is outside of buffer bounds');
    }
    let maxLength = parseArrayIndex(length, byteLength - start);
    if (maxLength > byteLength - start) maxLength = byteLength - start;
    if (maxLength === 0) return 0;
    return host.write(bytes, string, start, maxLength, encoding);
  };
}

const asciiWriteStatic = makeWrite(encodingsMap.ascii);
const latin1WriteStatic = makeWrite(encodingsMap.latin1);
const utf8WriteStatic = makeWrite(UTF8);
const ucs2Write = makeWrite(encodingsMap.utf16le);
const hexWrite = makeWrite(encodingsMap.hex);
const base64Write = makeWrite(encodingsMap.base64);
const base64urlWrite = makeWrite(encodingsMap.base64url);

function byteLengthUtf8(string: string): number {
  return host.byteLengthUtf8(string);
}

function compare(a: unknown, b: unknown): number {
  return host.compare(viewOf(a), viewOf(b));
}

// Node's CompareOffset.
function compareOffset(source: unknown, target: unknown, targetStart?: unknown, sourceStart?: unknown,
                       targetEnd?: unknown, sourceEnd?: unknown): number {
  const sourceBytes = viewOf(source);
  const targetBytes = viewOf(target);
  const targetStartIndex = parseArrayIndex(targetStart, 0);
  const sourceStartIndex = parseArrayIndex(sourceStart, 0);
  const targetEndIndex = parseArrayIndex(targetEnd, targetBytes.byteLength);
  const sourceEndIndex = parseArrayIndex(sourceEnd, sourceBytes.byteLength);
  if (sourceStartIndex > sourceBytes.byteLength) {
    throw nativeError(RangeError, 'ERR_OUT_OF_RANGE', 'The value of "sourceStart" is out of range.');
  }
  if (targetStartIndex > targetBytes.byteLength) {
    throw nativeError(RangeError, 'ERR_OUT_OF_RANGE', 'The value of "targetStart" is out of range.');
  }
  return host.compareOffset(sourceBytes, targetBytes, targetStartIndex, sourceStartIndex, targetEndIndex,
                            sourceEndIndex);
}

// Node's SlowCopy: the indices are the caller's to check.
function copy(source: ArrayBufferView, target: ArrayBufferView, targetStart: number, sourceStart: number,
              count: number): number {
  return host.copy(bytesOf(source), bytesOf(target), targetStart, sourceStart, count);
}

// V8's `Value::Uint32Value`.
function uint32Value(value: unknown): number {
  if (typeof value === 'bigint') {
    throw new TypeError('Cannot convert a BigInt value to a number');
  }
  return Number(value) >>> 0;
}

// Node's Fill: -2 when the range is out of bounds, -1 when `value` gives no bytes to fill
// with; a view's bytes, a string encoded as `encoding`, anything else as a byte.
function fill(buf: unknown, value: unknown, start: unknown, end: unknown, encoding?: unknown): number {
  const bytes = viewOf(buf);
  const from = parseArrayIndex(start, 0);
  const to = parseArrayIndex(end, 0);
  if (from > to || to > bytes.byteLength) return -2;
  if (isArrayBufferView(value)) {
    return host.fillBuffer(bytes, bytesOf(value), from, to);
  }
  if (typeof value !== 'string') {
    TypedArrayPrototypeFill(bytes, uint32Value(value) & 255, from, to);
    return 0;
  }
  const name = normalizeEncoding(encoding);
  const number = name === undefined ? UTF8 : encodingsMap[name];
  return host.fillString(bytes, value, from, to, number);
}

/** Whether the memory of `input` went to another owner: Node reads it as empty then. */
function isDetached(input: ArrayBufferView | ArrayBufferLike): boolean {
  const buffer = isArrayBufferView(input) ? input.buffer : input;
  return isArrayBuffer(buffer) && ArrayBufferPrototypeGetDetached(buffer);
}

function isAscii(input: ArrayBufferView | ArrayBufferLike): boolean {
  return isDetached(input) || host.isAscii(bytesOf(input));
}

function isUtf8(input: ArrayBufferView | ArrayBufferLike): boolean {
  return isDetached(input) || host.isUtf8(bytesOf(input));
}

function isLatin1(input: string): boolean {
  return host.isLatin1(input);
}

function stringLengthUtf8(input: ArrayBufferView | ArrayBufferLike): number {
  return host.stringLengthUtf8(bytesOf(input));
}

function indexOfString(buf: ArrayBufferView, needle: string, byteOffset: number, encoding: number, dir: boolean,
                       end: unknown): number {
  return host.indexOfString(viewOf(buf), needle, byteOffset, encoding, dir, integerValue(end));
}

function indexOfBuffer(buf: ArrayBufferView, needle: ArrayBufferView, byteOffset: number, encoding: number,
                       dir: boolean, end: unknown): number {
  return host.indexOfBuffer(viewOf(buf), viewOf(needle), byteOffset, encoding, dir, integerValue(end));
}

function indexOfNumber(buf: ArrayBufferView, needle: number, byteOffset: number, dir: boolean, end: unknown): number {
  return host.indexOfNumber(viewOf(buf), needle, byteOffset, dir, integerValue(end));
}

function swap16(buf: ArrayBufferView): void {
  host.swap16(viewOf(buf));
}

function swap32(buf: ArrayBufferView): void {
  host.swap32(viewOf(buf));
}

function swap64(buf: ArrayBufferView): void {
  host.swap64(viewOf(buf));
}

function atob(input: string): string | -1 | -2 | -3 {
  return host.atob(input);
}

function btoa(input: string): string | -1 {
  return host.btoa(input);
}

// Node's CreateUnsafeArrayBuffer: memory left as the allocator gives it. Vela's
// ArrayBuffers start zeroed.
function createUnsafeArrayBuffer(size: number): ArrayBuffer {
  return new ArrayBuffer(size);
}

function arrayBufferAlignedOffset(buffer: ArrayBuffer, alignment: number): number {
  return host.arrayBufferAlignedOffset(buffer, alignment);
}

declare function __vela_native(name: 'bufferPin', buffer: ArrayBuffer): void;

// Node's SetDetachKey: an ArrayBuffer only who has `key` may detach; here nobody has.
function setDetachKey(buffer: ArrayBuffer, _key: symbol): void {
  __vela_native('bufferPin', buffer);
}

export {
  nativeError,
  arrayBufferAlignedOffset,
  asciiSlice,
  asciiWriteStatic,
  atob,
  base64Slice,
  base64Write,
  base64urlSlice,
  base64urlWrite,
  btoa,
  byteLengthUtf8,
  compare,
  compareOffset,
  copy,
  createUnsafeArrayBuffer,
  fill,
  hexSlice,
  hexWrite,
  indexOfBuffer,
  indexOfNumber,
  indexOfString,
  isAscii,
  isLatin1,
  isUtf8,
  kMaxLength,
  kStringMaxLength,
  latin1Slice,
  latin1WriteStatic,
  setDetachKey,
  stringLengthUtf8,
  swap16,
  swap32,
  swap64,
  ucs2Slice,
  ucs2Write,
  utf8Slice,
  utf8WriteStatic,
};
