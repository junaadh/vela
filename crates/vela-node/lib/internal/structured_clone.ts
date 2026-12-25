// WHATWG HTML structuredClone() for Vela, after V8 ValueSerializer.

import {
  DOMException,
  cloneDOMException,
  isDOMException,
  messaging_clone_symbol,
  messaging_copy_symbol,
  messaging_transfer_symbol,
} from 'node:internal/per_context/domexception';
import type { MessagePort, PortTransfer } from 'node:internal/worker/io';
import { exists as builtinExists } from 'vela:node/builtins';
import * as temporal from 'vela:node/temporal';
import { cloneBlob, isBlob } from 'node:internal/blob';
import { isMarkedAsUntransferable } from 'node:internal/buffer';
import { createKey, CryptoKey, cryptoKeyParts, isCryptoKey } from 'node:internal/crypto/cryptokey';
import { getKeyObjectHandle, isKeyObject, KeyObject, keyObjectOf } from 'node:internal/crypto/keys';
import { X509Certificate, cloneX509Certificate, isX509Certificate } from 'node:internal/crypto/x509';
import { isURLInstance, isURLSearchParamsInstance } from 'node:internal/url';
import { isHeaders } from 'node:internal/fetch';
import { isUncloneableHere } from 'node:internal/events/websocket';
import { codes } from 'node:internal/errors';
import { exoticProxies } from 'node:internal/util';
import { cloneWasm, isMarkedUncloneable, programMarked } from 'node:internal/uncloneable';
import {
  kClone,
  kCloneable,
  kDeserialize,
  kTransfer,
  kTransferable,
  kTransferList,
  receiverOf,
  transferMode,
  type Receiver,
  type Transferable,
  type Transferred,
} from 'node:internal/worker/js_transferable';
import {
  isArgumentsObject,
  isArrayBuffer,
  isBigIntObject,
  isBooleanObject,
  isDataView,
  isDate,
  isGeneratorObject,
  isMap,
  isMapIterator,
  isModuleNamespaceObject,
  isNativeError,
  isNumberObject,
  isPromise,
  isProxy,
  isRegExp,
  isSet,
  isSetIterator,
  isSharedArrayBuffer,
  isStringObject,
  isSymbolObject,
  isTypedArray,
  isWeakMap,
  isWeakRef,
  isWeakSet,
  isFinalizationRegistry,
} from 'node:internal/util/types';

const { ERR_INVALID_ARG_TYPE, ERR_MISSING_ARGS } = codes;

const {
  Array,
  ArrayIsArray,
  ArrayBuffer,
  ArrayBufferPrototypeGetByteLength,
  ArrayBufferPrototypeGetMaxByteLength,
  ArrayBufferPrototypeGetResizable,
  ArrayIteratorPrototype,
  AsyncIteratorPrototype,
  BigInt64Array,
  BigIntPrototypeValueOf,
  BigUint64Array,
  Boolean,
  BooleanPrototypeValueOf,
  DataView,
  Date,
  DatePrototypeGetTime,
  Error,
  EvalError,
  Float16Array,
  Float32Array,
  Float64Array,
  FunctionPrototypeCall,
  FunctionPrototypeToString,
  Int8Array,
  Int16Array,
  Int32Array,
  IteratorHelperPrototype,
  Map,
  MapPrototypeEntries,
  MapIteratorPrototypeNext,
  MapPrototypeSet,
  Number,
  NumberPrototypeValueOf,
  Object,
  ObjectDefineProperty,
  ObjectGetOwnPropertyDescriptor,
  ObjectGetPrototypeOf,
  ObjectKeys,
  ObjectPrototypeHasOwnProperty,
  ObjectPrototypeToString,
  RangeError,
  ReferenceError,
  ReflectApply,
  ReflectGet,
  RegExp,
  RegExpPrototypeGetFlags,
  RegExpPrototypeGetSource,
  RegExpStringIteratorPrototype,
  SafeMap,
  SafeSet,
  Set,
  SetPrototypeAdd,
  SetPrototypeValues,
  SetIteratorPrototypeNext,
  SharedArrayBuffer,
  SharedArrayBufferPrototypeGetByteLength,
  SharedArrayBufferPrototypeGetGrowable,
  SharedArrayBufferPrototypeGetMaxByteLength,
  String,
  StringIteratorPrototype,
  StringPrototypeCharCodeAt,
  StringPrototypeSlice,
  StringPrototypeSplit,
  StringPrototypeValueOf,
  SymbolIterator,
  SymbolPrototypeToString,
  SyntaxError,
  TypeError,
  Uint8Array,
  Uint8ClampedArray,
  Uint16Array,
  Uint32Array,
  URIError,
  WrapForValidIteratorPrototype,
  SafeWeakSet,
} = primordials;

const intlClassNames = [
  'Collator',
  'DateTimeFormat',
  'DisplayNames',
  'DurationFormat',
  'ListFormat',
  'Locale',
  'NumberFormat',
  'PluralRules',
  'RelativeTimeFormat',
  'Segmenter',
] as const;

const { getProxyDetails } = internalBinding('util');

const typedCtors = [
  Int8Array, Uint8Array, Uint8ClampedArray, Int16Array, Uint16Array, Int32Array,
  Uint32Array, Float16Array, Float32Array, Float64Array, BigInt64Array, BigUint64Array,
] as const;

export interface StructuredSerializeOptions {
  transfer?: Iterable<ArrayBuffer | MessagePort>;
}

declare function __vela_native(name: 'bufferDetach', buffer: ArrayBuffer): void;
declare function __vela_native(name: 'bufferDetached', buffer: ArrayBuffer): number;
declare function __vela_native(name: 'bufferMoves', buffer: ArrayBuffer): number;
declare function __vela_native(name: 'bufferCopy', source: ArrayBuffer, from: number, target: ArrayBuffer, to: number, count: number): void;
declare function __vela_native(name: 'bufferShare', source: SharedArrayBuffer, target: SharedArrayBuffer): void;
declare function __vela_native(name: 'viewKind', view: object): number;
declare function __vela_native(name: 'viewOutOfBounds', view: object): boolean;
declare function __vela_native(name: 'viewBuffer', view: object): ArrayBuffer;
declare function __vela_native(name: 'viewOffset', view: object): number;
declare function __vela_native(name: 'viewLength', view: object): number;
declare function __vela_native(name: 'viewTracks', view: object): boolean;
declare function __vela_native(name: 'propertyFlags', target: unknown, key: unknown): number;
// What the native clone leaves alone; filled on first use, as the modules may still be loading.
let cloneMarks: readonly unknown[] | undefined;

declare function __vela_native(name: 'structuredClonePlain', value: unknown, marks: readonly unknown[]): unknown;

function dataCloneError(message: string): DOMException {
  return new DOMException(message, 'DataCloneError');
}

function fail(value: unknown): never {
  throw dataCloneError(`${cloneLabel(value)} could not be cloned.`);
}

/** How V8 names `value` in a DataCloneError. */
export function cloneLabel(value: unknown): string {
  const t = typeof value;
  // V8 prints a proxied function as its target.
  if (t === 'function' && isProxy(value)) return cloneLabel(getProxyDetails(value, false));
  if (t === 'function') return FunctionPrototypeToString(value as () => void);
  if (t === 'symbol') return SymbolPrototypeToString(value as symbol);
  if (isSymbolObject(value)) return '[object Symbol]';
  if (isProxy(value)) return ArrayIsArray(value) ? '[object Array]' : '#<Object>';
  if (isGeneratorObject(value)) {
    return isAsyncGeneratorObject(value) ? '[object AsyncGenerator]' : '[object Generator]';
  }
  if (isMapIterator(value)) return '[object Map Iterator]';
  if (isSetIterator(value)) return '[object Set Iterator]';
  if (isArrayIterator(value)) return '[object Array Iterator]';
  if (hasDirectProto(value, StringIteratorPrototype)) return '[object String Iterator]';
  if (hasDirectProto(value, RegExpStringIteratorPrototype)) return '[object RegExp String Iterator]';
  if (hasDirectProto(value, IteratorHelperPrototype)) return '[object Iterator Helper]';
  if (hasDirectProto(value, WrapForValidIteratorPrototype)) return '[object Object]';
  const segmented = segmentLabel(value);
  if (segmented !== undefined) return segmented;
  if (isTypedArray(value) && __vela_native('viewOutOfBounds', value as object)) return '[object Object]';
  if (isDataView(value) && __vela_native('viewOutOfBounds', value as object)) return '[object Object]';
  if (isWeakMap(value)) return '#<WeakMap>';
  if (isWeakSet(value)) return '#<WeakSet>';
  if (isWeakRef(value)) return '#<WeakRef>';
  if (isFinalizationRegistry(value)) return '#<FinalizationRegistry>';
  if (isPromise(value)) return '#<Promise>';
  if (isArgumentsObject(value) || value === globalThis) return '#<Object>';
  if (isDisposable(value)) return '#<DisposableStack>';
  const intl = intlClass(value);
  if (intl !== undefined) return intl;
  if (typeof value === 'object' && value !== null && cloneWasm(value) !== undefined) {
    // `[object WebAssembly.Memory]`: V8 names the class.
    return `#<${StringPrototypeSlice(ObjectPrototypeToString(value), 20, -1)}>`;
  }
  const text = ObjectPrototypeToString(value);
  return text === '[object Object]' ? '#<Object>' : text;
}

function hasDirectProto(value: unknown, proto: object): boolean {
  return value !== null && typeof value === 'object' && ObjectGetPrototypeOf(value) === proto;
}

function isArrayIterator(value: unknown): boolean {
  return hasDirectProto(value, ArrayIteratorPrototype);
}

function isAsyncGeneratorObject(value: unknown): boolean {
  if (!isGeneratorObject(value) || value === null || typeof value !== 'object') return false;
  let proto = ObjectGetPrototypeOf(value);
  while (proto !== null) {
    if (proto === AsyncIteratorPrototype) return true;
    proto = ObjectGetPrototypeOf(proto);
  }
  return false;
}

interface Segmenter {
  segment(input: string): object;
}

let segmentsPrototype: object | null = null;
let segmentIteratorPrototype: object | null = null;

/** What a clone says of an Intl segments object or its iterator. */
function segmentLabel(value: unknown): string | undefined {
  if (value === null || typeof value !== 'object') return undefined;
  if (segmentsPrototype === null) {
    const flags = __vela_native('propertyFlags', globalThis, 'Intl');
    if (flags < 0 || (flags & 16) !== 0) return undefined;
    const intl = ReflectGet(globalThis, 'Intl') as { Segmenter?: new () => Segmenter } | undefined;
    if (intl === undefined || intl.Segmenter === undefined) return undefined;
    const segments = new intl.Segmenter().segment('');
    segmentsPrototype = ObjectGetPrototypeOf(segments);
    const iterate = ReflectGet(segments, SymbolIterator) as () => object;
    segmentIteratorPrototype = ObjectGetPrototypeOf(ReflectApply(iterate, segments, []));
  }
  const proto = ObjectGetPrototypeOf(value);
  if (proto === segmentsPrototype) return '#<Object>';
  return proto === segmentIteratorPrototype ? '[object Segmenter String Iterator]' : undefined;
}

function isDisposable(value: unknown): boolean {
  const C = ReflectGet(globalThis, 'DisposableStack') as { prototype: object } | undefined;
  if (C === undefined || value === null || typeof value !== 'object') return false;
  const desc = ObjectGetOwnPropertyDescriptor(C.prototype, 'disposed');
  if (desc === undefined || desc.get === undefined) return false;
  try {
    FunctionPrototypeCall(desc.get, value);
    return true;
  } catch {
    return false;
  }
}

/** What a clone says of an instance of an Intl class, or of a subclass of one. */
function intlClass(value: unknown): string | undefined {
  // A lazy Intl is still an EXPORT accessor. Reading it would load the module;
  // no Intl instance exists until something has already loaded Intl.
  const flags = __vela_native('propertyFlags', globalThis, 'Intl');
  if (flags < 0 || (flags & 16) !== 0) return undefined;
  const intl = ReflectGet(globalThis, 'Intl') as Record<string, { prototype: object }> | undefined;
  if (intl === undefined || value === null || typeof value !== 'object') return undefined;
  const first = ObjectGetPrototypeOf(value);
  let proto = first;
  while (proto !== null) {
    for (let i = 0; i < intlClassNames.length; i++) {
      const name = intlClassNames[i];
      if (proto !== intl[name]?.prototype) continue;
      if (name === 'Locale') return '[object Intl.Locale]';
      const made = first === null || first === proto ? undefined : ownData(first, 'constructor')?.value;
      return `#<${typeof made === 'function' ? made.name : name}>`;
    }
    // A subclass prototype names its constructor; an instance used as a prototype does not.
    if (ownData(proto, 'constructor') === undefined) return undefined;
    proto = ObjectGetPrototypeOf(proto);
  }
  return undefined;
}

function ownData(object: object, key: string): { value: unknown } | undefined {
  const desc = ObjectGetOwnPropertyDescriptor(object, key);
  if (desc === undefined || !('value' in desc)) return undefined;
  return { value: desc.value };
}

function define(out: object, key: string, value: unknown, enumerable = true): void {
  ObjectDefineProperty(out, key, {
    __proto__: null,
    value,
    writable: true,
    enumerable,
    configurable: true,
  });
}

function arrayIndex(key: string): number {
  if (key.length === 0) return -1;
  let n = 0;
  for (let i = 0; i < key.length; i++) {
    const c = StringPrototypeCharCodeAt(key, i);
    if (c < 48 || c > 57) return -1;
    if (i > 0 && n === 0) return -1;
    n = n * 10 + (c - 48);
    if (n >= 0xffffffff) return -1;
  }
  return n;
}

function errorClass(name: string): new (message?: string) => Error {
  if (name === 'EvalError') return EvalError;
  if (name === 'RangeError') return RangeError;
  if (name === 'ReferenceError') return ReferenceError;
  if (name === 'SyntaxError') return SyntaxError;
  if (name === 'TypeError') return TypeError;
  if (name === 'URIError') return URIError;
  return Error;
}

function cloneError(err: object, seen: Map<object, unknown>): object {
  if (isDOMException(err)) {
    const out = cloneDOMException(err);
    seen.set(err, out);
    const stack = ReflectGet(err, 'stack');
    define(out, 'stack', typeof stack === 'string' ? stack : undefined, false);
    return out;
  }
  const name = String(ReflectGet(err, 'name'));
  const message = ownData(err, 'message');
  const Ctor = errorClass(name);
  const out = message === undefined ? new Ctor() : new Ctor(String(message.value));
  seen.set(err, out);
  const stack = ReflectGet(err, 'stack');
  define(out, 'stack', typeof stack === 'string' ? stack : undefined, false);
  const cause = ownData(err, 'cause');
  // The copy's `cause` is not enumerable, however the original's was.
  if (cause !== undefined) define(out, 'cause', cloneValue(cause.value, seen), false);
  return out;
}

function cloneBuffer(src: ArrayBuffer, seen: Map<object, unknown>): ArrayBuffer {
  const existing = seen.get(src);
  if (existing !== undefined) return existing as ArrayBuffer;
  if (__vela_native('bufferDetached', src) === 1) {
    throw dataCloneError('An ArrayBuffer is detached and could not be cloned.');
  }
  const len = ArrayBufferPrototypeGetByteLength(src);
  const out = ArrayBufferPrototypeGetResizable(src)
    ? new ArrayBuffer(len, { maxByteLength: ArrayBufferPrototypeGetMaxByteLength(src) })
    : new ArrayBuffer(len);
  __vela_native('bufferCopy', src, 0, out, 0, len);
  seen.set(src, out);
  return out;
}

function cloneShared(src: SharedArrayBuffer, seen: Map<object, unknown>): SharedArrayBuffer {
  const existing = seen.get(src);
  if (existing !== undefined) return existing as SharedArrayBuffer;
  const len = SharedArrayBufferPrototypeGetByteLength(src);
  const out = SharedArrayBufferPrototypeGetGrowable(src)
    ? new SharedArrayBuffer(len, { maxByteLength: SharedArrayBufferPrototypeGetMaxByteLength(src) })
    : new SharedArrayBuffer(len);
  __vela_native('bufferShare', src, out);
  seen.set(src, out);
  return out;
}

function cloneView(src: object, seen: Map<object, unknown>): object {
  const existing = seen.get(src);
  if (existing !== undefined) return existing as object;
  // Detached first: a view of a detached buffer is out of bounds too.
  const buffer = __vela_native('viewBuffer', src);
  if (__vela_native('bufferDetached', buffer) === 1) {
    throw dataCloneError('An ArrayBuffer is detached and could not be cloned.');
  }
  if (__vela_native('viewOutOfBounds', src)) fail(src);
  const cloned = isSharedArrayBuffer(buffer)
    ? cloneShared(buffer as SharedArrayBuffer, seen)
    : cloneBuffer(buffer, seen);
  const kind = __vela_native('viewKind', src);
  const offset = __vela_native('viewOffset', src);
  const length = __vela_native('viewLength', src);
  const track = __vela_native('viewTracks', src);
  let out: object;
  if (kind === 255) {
    out = track ? new DataView(cloned, offset) : new DataView(cloned, offset, length);
  } else {
    const Ctor = typedCtors[kind] as new (buf: ArrayBufferLike, offset: number, length?: number) => object;
    out = track ? new Ctor(cloned, offset) : new Ctor(cloned, offset, length);
  }
  seen.set(src, out);
  return out;
}

/** The built-in kind of `obj`, by slot brands rather than prototype or `instanceof`. */
export function builtinKind(obj: object): string {
  if (isProxy(obj)) return 'proxy';
  if (isBooleanObject(obj)) return 'boolean';
  if (isNumberObject(obj)) return 'number';
  if (isStringObject(obj)) return 'string';
  if (isBigIntObject(obj)) return 'bigint';
  if (isSymbolObject(obj)) return 'symbol';
  if (isDate(obj)) return 'date';
  if (isRegExp(obj)) return 'regexp';
  if (isArrayBuffer(obj)) return 'arraybuffer';
  if (isSharedArrayBuffer(obj)) return 'shared';
  if (isTypedArray(obj) || isDataView(obj)) return 'view';
  if (isMap(obj)) return 'map';
  if (isSet(obj)) return 'set';
  if (isNativeError(obj) || isDOMException(obj)) return 'error';
  if (isWeakMap(obj)) return 'weakmap';
  if (isWeakSet(obj)) return 'weakset';
  if (isWeakRef(obj)) return 'weakref';
  if (isFinalizationRegistry(obj)) return 'finalization';
  if (isPromise(obj)) return 'promise';
  if (ArrayIsArray(obj)) return 'array';
  return 'object';
}

/** Whether `obj`, of built-in kind `kind`, is one neither serializer can write. */
export function isUncloneable(obj: object, kind: string): boolean {
  return (
    kind === 'proxy' || kind === 'symbol' || kind === 'weakmap' || kind === 'weakset' || kind === 'weakref' ||
    kind === 'finalization' || kind === 'promise' || isGeneratorObject(obj) || isMapIterator(obj) ||
    isSetIterator(obj) || isArrayIterator(obj) || hasDirectProto(obj, StringIteratorPrototype) ||
    hasDirectProto(obj, RegExpStringIteratorPrototype) || hasDirectProto(obj, IteratorHelperPrototype) ||
    hasDirectProto(obj, WrapForValidIteratorPrototype) || segmentLabel(obj) !== undefined || isArgumentsObject(obj) ||
    isModuleNamespaceObject(obj) ||
    isDisposable(obj) || intlClass(obj) !== undefined || cloneWasm(obj) === null || temporal.kind(obj) !== 0 ||
    obj === globalThis
  );
}

export function snapshotMap(map: Map<unknown, unknown>): [unknown, unknown][] {
  const out: [unknown, unknown][] = [];
  const iterator = MapPrototypeEntries(map);
  for (;;) {
    const step = MapIteratorPrototypeNext(iterator);
    if (step.done) return out;
    const pair = step.value as [unknown, unknown];
    out[out.length] = [pair[0], pair[1]];
  }
}

export function snapshotSet(set: Set<unknown>): unknown[] {
  const out: unknown[] = [];
  const iterator = SetPrototypeValues(set);
  for (;;) {
    const step = SetIteratorPrototypeNext(iterator);
    if (step.done) return out;
    out[out.length] = step.value;
  }
}

function cloneKeys(src: object, out: object, seen: Map<object, unknown>, skipIndex: boolean, length: number): void {
  const keys = ObjectKeys(src);
  for (let i = 0; i < keys.length; i++) {
    const key = keys[i];
    if (skipIndex) {
      const index = arrayIndex(key);
      if (index >= 0 && index < length) continue;
    }
    // V8 skips a key a getter deleted; it does not ask again whether it is enumerable.
    if (!ObjectPrototypeHasOwnProperty(src, key)) continue;
    define(out, key, cloneValue(ReflectGet(src, key), seen));
  }
}

interface HostObject {
  [messaging_copy_symbol](): object | undefined;
  [messaging_transfer_symbol](): PortTransfer | undefined;
}

// What Node's receiving end cannot make again, thrown where it is sent.
const unreadable = new SafeWeakSet<object>();

/** Whether `error` is one that Node has on the receiving end, where it is a 'messageerror'. */
export function isUnreadable(error: unknown): error is Error {
  return typeof error === 'object' && error !== null && unreadable.has(error);
}

// Node's names for the classes whose instances move.
const transferredClasses = new SafeSet([
  'internal/abort_controller:ClonedAbortSignal',
  'internal/fs/promises:FileHandle',
  'internal/webstreams/readablestream:TransferredReadableStream',
  'internal/webstreams/transformstream:TransferredTransformStream',
  'internal/webstreams/writablestream:TransferredWritableStream',
]);

/** The error Node's receiving end has for a class it does not know. */
function unknownClass(spec: string): never {
  const module = StringPrototypeSplit(spec, ':', 2)[0];
  const error = new Error(builtinExists(module) ? `Unknown deserialize spec ${spec}` : `Missing internal module '${module}'`);
  unreadable.add(error);
  throw error;
}

function cloneMarked(obj: object, mode: number): never {
  if ((mode & kCloneable) !== 0) {
    unknownClass((obj as { [kClone](): Transferred })[kClone]().deserializeInfo);
  }
  throw dataCloneError((mode & kTransferable) !== 0
    ? 'Object that needs transfer was found in message but not listed in transferList'
    : 'Cannot clone object of unsupported type.');
}

function cloneValue(val: unknown, seen: Map<object, unknown>): unknown {
  if (val === null || val === undefined) return val;
  const t = typeof val;
  if (t === 'boolean' || t === 'number' || t === 'string' || t === 'bigint') return val;
  if (t === 'function' || t === 'symbol') fail(val);

  const obj = val as object;
  if (seen.has(obj)) return seen.get(obj);
  // Of Node's exotic objects that are proxies here, none has a copy.
  if (exoticProxies.has(obj)) throw dataCloneError('Cannot clone object of unsupported type.');
  const kind = builtinKind(obj);
  if (kind === 'proxy') fail(obj);
  const key = isKeyObject(obj) ? keyObjectOf(getKeyObjectHandle(obj))
    : isCryptoKey(obj) ? createKey(...cryptoKeyParts(obj)) : undefined;
  if (key !== undefined) {
    seen.set(obj, key);
    return key;
  }
  // What has its own copying is cloned though marked, as in Node.
  if ((kind === 'object' || kind === 'error') && isMarkedUncloneable(obj) && !isUncloneable(obj, kind) &&
      (obj as Partial<HostObject>)[messaging_copy_symbol] === undefined) {
    throw dataCloneError('Cannot clone object of unsupported type.');
  }

  if (kind === 'object') {
    const wasm = cloneWasm(obj);
    if (wasm) {
      seen.set(obj, wasm);
      return wasm;
    }
    const mode = transferMode(obj);
    if (mode !== undefined) cloneMarked(obj, mode);
  }

  // A Blob itself, not an object that inherits from one.
  if (isBlob(obj) && !isBlob(ObjectGetPrototypeOf(obj))) {
    const out = cloneBlob(obj);
    seen.set(obj, out);
    return out;
  }
  if (isX509Certificate(obj)) {
    const out = cloneX509Certificate(obj);
    seen.set(obj, out);
    return out;
  }
  const host = obj as Partial<HostObject>;
  if (host[messaging_copy_symbol] !== undefined) {
    const out = host[messaging_copy_symbol]();
    if (out !== undefined) {
      seen.set(obj, out);
      return out;
    }
  }
  if (host[messaging_transfer_symbol] !== undefined && host[messaging_transfer_symbol]() !== undefined) {
    throw dataCloneError('Object that needs transfer was found in message but not listed in transferList');
  }
  if (kind === 'boolean') {
    const out = new Boolean(BooleanPrototypeValueOf(obj));
    seen.set(obj, out);
    return out;
  }
  if (kind === 'number') {
    const out = new Number(NumberPrototypeValueOf(obj));
    seen.set(obj, out);
    return out;
  }
  if (kind === 'string') {
    const out = new String(StringPrototypeValueOf(obj));
    seen.set(obj, out);
    return out;
  }
  if (kind === 'bigint') {
    const out = Object(BigIntPrototypeValueOf(obj));
    seen.set(obj, out);
    return out;
  }
  if (kind === 'symbol') fail(obj);
  if (kind === 'date') {
    const out = new Date(DatePrototypeGetTime(obj));
    seen.set(obj, out);
    return out;
  }
  if (kind === 'regexp') {
    const out = new RegExp(RegExpPrototypeGetSource(obj as RegExp), RegExpPrototypeGetFlags(obj as RegExp));
    seen.set(obj, out);
    return out;
  }
  if (kind === 'arraybuffer') return cloneBuffer(obj as ArrayBuffer, seen);
  if (kind === 'shared') return cloneShared(obj as SharedArrayBuffer, seen);
  if (kind === 'view') return cloneView(obj, seen);
  if (kind === 'map') {
    const out = new Map();
    seen.set(obj, out);
    const entries = snapshotMap(obj as Map<unknown, unknown>);
    for (let i = 0; i < entries.length; i++) {
      MapPrototypeSet(out, cloneValue(entries[i][0], seen), cloneValue(entries[i][1], seen));
    }
    return out;
  }
  if (kind === 'set') {
    const out = new Set();
    seen.set(obj, out);
    const items = snapshotSet(obj as Set<unknown>);
    for (let i = 0; i < items.length; i++) SetPrototypeAdd(out, cloneValue(items[i], seen));
    return out;
  }
  if (kind === 'error') return cloneError(obj, seen);

  if (isUncloneable(obj, kind)) {
    fail(obj);
  }
  if (isURLInstance(obj) || isURLSearchParamsInstance(obj) || isHeaders(obj) || isUncloneableHere(obj)) {
    throw dataCloneError('Cannot clone object of unsupported type.');
  }

  if (kind === 'array') {
    const length = Number(ReflectGet(obj, 'length'));
    const out = new Array(length);
    seen.set(obj, out);
    for (let i = 0; i < length; i++) {
      const key = String(i);
      if (!ObjectPrototypeHasOwnProperty(obj, key)) continue;
      define(out, key, cloneValue(ReflectGet(obj, key), seen));
    }
    cloneKeys(obj, out, seen, true, length);
    return out;
  }

  const out = {};
  seen.set(obj, out);
  cloneKeys(obj, out, seen, false, 0);
  return out;
}

function invalidArg(name: string, expected: string, actual: unknown, message: string): never {
  const err = new ERR_INVALID_ARG_TYPE(name, expected, actual);
  err.message = message;
  throw err;
}

// For an object marked as one that moves which is none of Node's own.
const noReceiver: Receiver = { [kDeserialize]() {} };

interface Transfer {
  buffers: ArrayBuffer[];
  ports: Array<{ from: object; move: PortTransfer }>;
  hosts: Array<{ from: Transferable; to: Receiver }>;
  /** Why something an object moves with cannot move, for when the object has been asked for its data. */
  refused?: Error;
}

function readTransfer(options: object): Transfer {
  const transfer = ReflectGet(options, 'transfer');
  if (transfer === undefined) return { buffers: [], ports: [], hosts: [] };
  if (transfer === null || (typeof transfer !== 'object' && typeof transfer !== 'function')) {
    invalidArg(
      'options.transfer',
      'Iterable',
      transfer,
      "Failed to execute 'structuredClone': transfer in Options cannot be converted to sequence.",
    );
  }
  const method = ReflectGet(transfer as object, SymbolIterator);
  if (typeof method !== 'function') {
    invalidArg(
      'options.transfer',
      'Iterable',
      transfer,
      "Failed to execute 'structuredClone': transfer in Options cannot be converted to sequence.",
    );
  }
  const items: unknown[] = [];
  // The sequence conversion calls the object's own iterator, as Node's does.
  const iterator = ReflectApply(method as () => Iterator<unknown>, transfer, []) as Iterator<unknown>;
  for (;;) {
    const step = iterator.next();
    if (step.done) break;
    items[items.length] = step.value;
  }
  const seen = new SafeSet<unknown>();
  const buffers: ArrayBuffer[] = [];
  const ports: Transfer['ports'] = [];
  const hosts: Transfer['hosts'] = [];
  // What an object moves with comes after it.
  const listed = items.length;
  let refused: Error | undefined;
  for (let i = 0; i < items.length; i++) {
    const item = items[i];
    if (item === null || (typeof item !== 'object' && typeof item !== 'function')) {
      invalidArg(
        `options.transfer[${i}]`,
        'object',
        item,
        `Failed to execute 'structuredClone': transfer in Options[${i}] is not an object.`,
      );
    }
    if (isMarkedAsUntransferable(item)) throw dataCloneError('Cannot transfer object of unsupported type.');
    const move = (item as Partial<HostObject>)[messaging_transfer_symbol] !== undefined
      ? (item as HostObject)[messaging_transfer_symbol]()
      : undefined;
    if (move !== undefined) {
      if (seen.has(item)) throw dataCloneError('Transfer list contains duplicate MessagePort');
      if (move.remote) throw dataCloneError('Found invalid value in transferList.');
      if (move.closed) {
        const error = dataCloneError('MessagePort in transfer list is already detached');
        if (i < listed) throw error;
        refused ??= error;
        continue;
      }
      seen.add(item);
      ports[ports.length] = { from: item as object, move };
      continue;
    }
    const to = receiverOf(item) ?? (((transferMode(item) ?? 0) & kTransferable) !== 0 ? noReceiver : undefined);
    if (to !== undefined) {
      if (seen.has(item)) {
        throw dataCloneError(`Transfer list contains duplicate ${StringPrototypeSlice(ObjectPrototypeToString(item), 8, -1)}`);
      }
      seen.add(item);
      const from = item as Transferable;
      const nested = from[kTransferList]();
      for (let j = 0; j < nested.length; j++) items[items.length] = nested[j];
      hosts[hosts.length] = { from, to };
      continue;
    }
    if (!isArrayBuffer(item)) throw dataCloneError('Found invalid value in transferList.');
    if (__vela_native('bufferDetached', item) === 1 || __vela_native('bufferMoves', item) !== 0) {
      throw dataCloneError('Cannot transfer object of unsupported type.');
    }
    if (seen.has(item)) throw dataCloneError('Transfer list contains duplicate ArrayBuffer');
    seen.add(item);
    buffers[buffers.length] = item;
  }
  return { buffers, ports, hosts, refused };
}

export function structuredClone<T>(value: T, options?: StructuredSerializeOptions): T {
  if (arguments.length === 0) {
    throw new ERR_MISSING_ARGS('The value argument must be specified');
  }
  if (!programMarked() && options === undefined && value !== null && typeof value === 'object') {
    cloneMarks ??= [messaging_clone_symbol, messaging_copy_symbol, messaging_transfer_symbol,
      X509Certificate.prototype, KeyObject.prototype, CryptoKey.prototype];
    const fast = __vela_native('structuredClonePlain', value, cloneMarks);
    if (fast !== undefined) return fast as T;
  }
  let transferred: Transfer | undefined;
  if (options !== undefined && options !== null) {
    if (typeof options !== 'object' && typeof options !== 'function') {
      invalidArg(
        'options',
        'Object',
        options,
        "Failed to execute 'structuredClone': Options cannot be converted to a dictionary",
      );
    }
    transferred = readTransfer(options as object);
  }
  return cloneTransferring(value, transferred);
}

/** A message for a port: the clone, and the ports that came with it. A `remote` one's cannot move. */
export function cloneMessage(value: unknown, transfer: Iterable<unknown>, remote: boolean): { message: unknown; ports: MessagePort[]; hosts: Receiver[] } {
  const transferred = readTransfer({ transfer });
  if (remote && transferred.ports.length > 0) throw dataCloneError('Found invalid value in transferList.');
  const message = cloneTransferring(value, transferred);
  const ports: MessagePort[] = [];
  for (let i = 0; i < transferred.ports.length; i++) ports[i] = transferred.ports[i].move.port;
  const hosts: Receiver[] = [];
  for (let i = 0; i < transferred.hosts.length; i++) hosts[i] = transferred.hosts[i].to;
  return { message, ports, hosts };
}

function cloneTransferring<T>(value: T, transferred: Transfer | undefined): T {
  const seen = new SafeMap<object, unknown>();
  if (transferred !== undefined) {
    const { ports, hosts } = transferred;
    for (let i = 0; i < ports.length; i++) seen.set(ports[i].from, ports[i].move.port);
    for (let i = 0; i < hosts.length; i++) seen.set(hosts[i].from, hosts[i].to);
  }
  const cloned = cloneValue(value, seen) as T;
  if (transferred !== undefined) {
    const { buffers, ports, hosts } = transferred;
    const sent: object[] = [];
    for (let i = 0; i < hosts.length; i++) {
      const { data, deserializeInfo } = hosts[i].from[kTransfer]();
      if (transferred.refused !== undefined) throw transferred.refused;
      if (!transferredClasses.has(deserializeInfo)) unknownClass(deserializeInfo);
      sent[i] = cloneValue(data, seen) as object;
    }
    for (let i = 0; i < buffers.length; i++) __vela_native('bufferDetach', buffers[i]);
    for (let i = 0; i < ports.length; i++) ports[i].move.commit();
    for (let i = 0; i < hosts.length; i++) hosts[i].to[kDeserialize](sent[i]);
  }
  return cloned;
}
