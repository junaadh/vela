// `internalBinding('serdes')`: node_serdes.cc's `Serializer` and `Deserializer`, over the
// serializer of the VM (vela-vm/src/heap/serialize.rs). That one cannot call JavaScript:
// where a value needs it, it stops with a question, which is answered here.

import { FastBuffer } from 'node:internal/buffer';
import { builtinKind, cloneLabel, isUncloneable } from 'node:internal/structured_clone';
import { isHostInstance } from 'node:internal/uncloneable';
import { isAnyArrayBuffer, isArrayBufferView, isSharedArrayBuffer } from 'node:internal/util/types';

const {
  ArrayBuffer,
  BigIntPrototypeValueOf,
  BooleanPrototypeValueOf,
  DataView,
  Error,
  EvalError,
  Number,
  NumberPrototypeValueOf,
  Object,
  ObjectDefineProperty,
  ObjectGetOwnPropertyDescriptor,
  ObjectGetOwnPropertyNames,
  RangeError,
  ReferenceError,
  ReflectDeleteProperty,
  ReflectGet,
  RegExp,
  String,
  StringPrototypeValueOf,
  Symbol,
  SyntaxError,
  TypeError,
  URIError,
  Uint8Array,
  Uint8ClampedArray,
  Uint16Array,
  Uint32Array,
  Int8Array,
  Int16Array,
  Int32Array,
  Float16Array,
  Float32Array,
  Float64Array,
  BigInt64Array,
  BigUint64Array,
} = primordials;

// What the VM is asked to do: `write_op` and `read_op` there.
const ATTACH = 0;
const VALUE = 1;
const ANSWER = 2;
const DROP = 3;
const HEADER = 4;
const UINT32 = 5;
const UINT64 = 6;
const DOUBLE = 7;
const BYTES = 8;
const HOST_VIEWS = 9;
const VERSION = 9;
const TRANSFER = 10;
const RELEASE = 11;

// What it asks: `Ask` there.
const ASK_GET = 0;
const ASK_KIND = 1;
const ASK_HOST = 2;
const ASK_SHARED = 3;
const ASK_REFUSE = 4;
const ASK_REGEXP = 5;
const ASK_BOX = 6;
const ASK_RESIZABLE = 7;
const ASK_TRACKING = 8;
const ASK_ERROR = 9;
// 10: give an error its cause.

declare function __vela_native(name: 'serialize', op: number, serializer: Serializer, a?: unknown, b?: unknown): unknown;
declare function __vela_native(name: 'classCall', cls: object, kind: number): void;
declare function __vela_native(name: 'deserialize', op: number, deserializer: Deserializer, a?: unknown, b?: unknown): unknown;

/** Where a question is put: which, and what about. Read before anything else runs. */
const question: [number, unknown, unknown, unknown] = [0, undefined, undefined, undefined];

function asked(): [number, unknown, unknown] {
  const { 0: ask, 1: about, 2: more } = question;
  question[1] = question[2] = question[3] = undefined;
  return [ask, about, more];
}

/** Whether an object that is no view is a host object too, for a serializer of Vela's own. */
export const kIsHostObject: unique symbol = Symbol('kIsHostObject') as typeof kIsHostObject;
/** The shared buffer a number stands for, for a deserializer of Vela's own. */
export const kReceiveShared: unique symbol = Symbol('kReceiveShared') as typeof kReceiveShared;

type CloneError = (message: string) => unknown;

/** The tags of the classes of errors, which are read as they were written by `name`. */
const errorTags: Record<string, number | null | undefined> = {
  __proto__: null,
  EvalError: 69,
  RangeError: 82,
  ReferenceError: 70,
  SyntaxError: 83,
  TypeError: 84,
  URIError: 85,
};

function errorClass(tag: number): ErrorConstructor {
  if (tag === 69) return EvalError;
  if (tag === 82) return RangeError;
  if (tag === 70) return ReferenceError;
  if (tag === 83) return SyntaxError;
  if (tag === 84) return TypeError;
  if (tag === 85) return URIError;
  return Error;
}

/** V8's `WriteJSError`: the tag of its class, its message, its stack, and its cause if any. */
function errorParts(error: object): [number, string | undefined, unknown, boolean, unknown] {
  const message = ObjectGetOwnPropertyDescriptor(error, 'message');
  const cause = ObjectGetOwnPropertyDescriptor(error, 'cause');
  const tag = errorTags[`${ReflectGet(error, 'name')}`] ?? 0;
  const text = message !== undefined && 'value' in message ? `${message.value}` : undefined;
  const caused = cause !== undefined && 'value' in cause;
  return [tag, text, ReflectGet(error, 'stack'), caused, caused ? cause.value : undefined];
}

/** What an object that has slots of its own is: see `Write::known` in the VM. */
function kindOf(serializer: Serializer, object: object, hosted: boolean): unknown {
  if (typeof object === 'function') refuse(serializer, `${cloneLabel(object)} could not be cloned.`);
  if (serializer[kIsHostObject]?.(object)) return true;
  const kind = builtinKind(object);
  if (kind === 'error') return errorParts(object);
  if (kind === 'boolean') return [BooleanPrototypeValueOf(object as Boolean)];
  if (kind === 'number') return [NumberPrototypeValueOf(object as Number)];
  if (kind === 'string') return [StringPrototypeValueOf(object as String)];
  if (kind === 'bigint') return [BigIntPrototypeValueOf(object as BigInt)];
  if (isUncloneable(object, kind)) refuse(serializer, `${cloneLabel(object)} could not be cloned.`);
  return hosted || isHostInstance(object) ? true : undefined;
}

function refuse(serializer: Serializer, message: string): never {
  throw serializer._getDataCloneError(message);
}

function answerWriter(serializer: Serializer, ask: number, about: unknown, more: unknown): unknown {
  if (ask === ASK_GET) return ReflectGet(about as object, more as PropertyKey);
  if (ask === ASK_KIND) return kindOf(serializer, about as object, more === true);
  if (ask === ASK_HOST) {
    if (typeof serializer._writeHostObject !== 'function') refuse(serializer, `${cloneLabel(about)} could not be cloned.`);
    serializer._writeHostObject(about as object);
    return undefined;
  }
  if (ask === ASK_SHARED) {
    if (typeof serializer._getSharedArrayBufferId !== 'function') {
      refuse(serializer, '#<SharedArrayBuffer> could not be cloned.');
    }
    return Number(serializer._getSharedArrayBufferId(about as SharedArrayBuffer));
  }
  if (about === undefined) refuse(serializer, 'An ArrayBuffer is detached and could not be cloned.');
  refuse(serializer, `${cloneLabel(about)} could not be cloned.`);
}

/** Answers what the VM asks until the value is written. */
function writeAsked(serializer: Serializer): void {
  let done = false;
  try {
    for (;;) {
      const { 0: ask, 1: about, 2: more } = asked();
      const answer = answerWriter(serializer, ask, about, more);
      if (__vela_native('serialize', ANSWER, serializer, answer, question) === undefined) break;
    }
    done = true;
  } finally {
    if (!done) __vela_native('serialize', DROP, serializer);
  }
}

// Methods that a subclass may add.
export interface Serializer {
  _writeHostObject?(object: object): void;
}

export class Serializer {
  declare _getDataCloneError: CloneError;
  declare _getSharedArrayBufferId?: (buffer: SharedArrayBuffer) => number;
  declare [kIsHostObject]?: (object: object) => boolean;

  constructor() {
    if (new.target === undefined) needsNew('Serializer');
    __vela_native('serialize', ATTACH, this);
  }

  writeHeader(): void {
    if (__vela_native('serialize', HEADER, this) === false) throw new TypeError('Illegal invocation');
  }

  writeValue(value: unknown): boolean {
    const left = __vela_native('serialize', VALUE, this, value, question);
    if (left === false) throw new TypeError('Illegal invocation');
    if (left !== undefined) writeAsked(this);
    return true;
  }

  releaseBuffer(): Buffer {
    const bytes = __vela_native('serialize', RELEASE, this, FastBuffer.prototype);
    if (bytes === false) throw new TypeError('Illegal invocation');
    return bytes as Buffer;
  }

  transferArrayBuffer(id: number, arrayBuffer: ArrayBuffer): void {
    id = id >>> 0;
    if (!isAnyArrayBuffer(arrayBuffer) || isSharedArrayBuffer(arrayBuffer)) {
      throw typeError('arrayBuffer must be an ArrayBuffer');
    }
    __vela_native('serialize', TRANSFER, this, id, arrayBuffer);
  }

  writeUint32(value: number): void {
    __vela_native('serialize', UINT32, this, value >>> 0);
  }

  writeUint64(hi: number, lo: number): void {
    __vela_native('serialize', UINT64, this, hi >>> 0, lo >>> 0);
  }

  writeDouble(value: number): void {
    __vela_native('serialize', DOUBLE, this, +value);
  }

  writeRawBytes(source: ArrayBufferView): void {
    if (!isArrayBufferView(source)) throw typeError('source must be a TypedArray or a DataView');
    __vela_native('serialize', BYTES, this, source);
  }

  _setTreatArrayBufferViewsAsHostObjects(mode: boolean): void {
    __vela_native('serialize', HOST_VIEWS, this, !!mode);
  }
}

/** An error as node_serdes.cc makes it: a `TypeError` with a `code`. */
function typeError(message: string, code = 'ERR_INVALID_ARG_TYPE'): TypeError {
  const error = new TypeError(message) as TypeError & { code: string };
  error.code = code;
  return error;
}

function needsNew(name: string): never {
  throw typeError(`Class constructor ${name} cannot be invoked without 'new'`, 'ERR_CONSTRUCT_CALL_REQUIRED');
}

/** Gives `cls` what a function template of V8 has: a constructor that runs without `new`,
 * and methods that can be listed, before the constructor. */
function likeTemplate(cls: { prototype: object }): void {
  __vela_native('classCall', cls, 1);
  const { prototype } = cls;
  const names = ObjectGetOwnPropertyNames(prototype);
  for (let i = 0; i < names.length; i++) {
    const name = names[i];
    if (name !== 'constructor') {
      ObjectDefineProperty(prototype, name, { __proto__: null, enumerable: true });
    }
  }
  ReflectDeleteProperty(prototype, 'constructor');
  ObjectDefineProperty(prototype, 'constructor', {
    __proto__: null,
    value: cls,
    writable: true,
    enumerable: false,
    configurable: true,
  });
}

likeTemplate(Serializer);

const views = [
  Int8Array, Uint8Array, Uint8ClampedArray, Int16Array, Uint16Array, Int32Array,
  Uint32Array, Float16Array, Float32Array, Float64Array, BigInt64Array, BigUint64Array,
] as const;

function unreadable(): Error {
  return new Error('Unable to deserialize cloned data.');
}

function answerReader(deserializer: Deserializer, ask: number, about: unknown, more: unknown, last: unknown): unknown {
  if (ask === ASK_HOST) {
    if (typeof deserializer._readHostObject !== 'function') throw unreadable();
    const object = deserializer._readHostObject();
    if ((typeof object !== 'object' || object === null) && typeof object !== 'function') {
      throw new TypeError('readHostObject must return an object');
    }
    return object;
  }
  if (ask === ASK_BOX) return Object(about);
  // One that is not valid throws its own error.
  if (ask === ASK_REGEXP) return new RegExp(about as string, more as string);
  if (ask === ASK_RESIZABLE) return new ArrayBuffer(about as number, { maxByteLength: more as number });
  if (ask === ASK_TRACKING) {
    const View = (about === 255 ? DataView : views[about as number]) as new (buffer: ArrayBuffer, offset: number) => ArrayBufferView;
    return new View(more as ArrayBuffer, last as number);
  }
  if (ask === ASK_SHARED) {
    if (deserializer[kReceiveShared] === undefined) throw unreadable();
    return deserializer[kReceiveShared](about as number);
  }
  if (ask === ASK_ERROR) {
    const ErrorClass = errorClass(about as number);
    const error = more === undefined ? new ErrorClass() : new ErrorClass(more as string);
    error.stack = last as string | undefined;
    return error;
  }
  ObjectDefineProperty(about as Error, 'cause', {
    __proto__: null,
    value: more,
    writable: true,
    enumerable: false,
    configurable: true,
  });
  return about;
}

function readAsked(deserializer: Deserializer): unknown {
  let done = false;
  try {
    for (;;) {
      const last = question[3];
      const { 0: ask, 1: about, 2: more } = asked();
      const answer = answerReader(deserializer, ask, about, more, last);
      const value = __vela_native('deserialize', ANSWER, deserializer, answer, question);
      if (value === question) continue;
      if (value === deserializer) throw unreadable();
      done = true;
      return value;
    }
  } finally {
    if (!done) __vela_native('deserialize', DROP, deserializer);
  }
}

export interface Deserializer {
  _readHostObject?(): object;
}

export class Deserializer {
  declare buffer: ArrayBufferView;
  declare readRawBytes: (length: number) => Buffer;
  declare [kReceiveShared]?: (id: number) => SharedArrayBuffer;

  constructor(buffer: ArrayBufferView) {
    if (new.target === undefined) needsNew('Deserializer');
    if (!isArrayBufferView(buffer)) throw typeError('buffer must be a TypedArray or a DataView');
    this.buffer = buffer;
    __vela_native('deserialize', ATTACH, this, buffer);
  }

  readHeader(): boolean {
    if (__vela_native('deserialize', HEADER, this) === undefined) {
      throw new Error('Unable to deserialize cloned data due to invalid or unsupported version.');
    }
    return true;
  }

  readValue(): unknown {
    const value = __vela_native('deserialize', VALUE, this, undefined, question);
    if (value === question) return readAsked(this);
    if (value === this) {
      __vela_native('deserialize', DROP, this);
      throw unreadable();
    }
    return value;
  }

  getWireFormatVersion(): number {
    return __vela_native('deserialize', VERSION, this) as number;
  }

  transferArrayBuffer(id: number, arrayBuffer: ArrayBuffer | SharedArrayBuffer): void {
    id = id >>> 0;
    if (!isAnyArrayBuffer(arrayBuffer)) throw typeError('arrayBuffer must be an ArrayBuffer or SharedArrayBuffer');
    __vela_native('deserialize', TRANSFER, this, id, arrayBuffer);
  }

  readUint32(): number {
    const value = __vela_native('deserialize', UINT32, this);
    if (value === undefined) throw new Error('ReadUint32() failed');
    return value as number;
  }

  readUint64(): [number, number] {
    const value = __vela_native('deserialize', UINT64, this);
    if (value === undefined) throw new Error('ReadUint64() failed');
    return value as [number, number];
  }

  readDouble(): number {
    const value = __vela_native('deserialize', DOUBLE, this);
    if (value === undefined) throw new Error('ReadDouble() failed');
    return value as number;
  }

  _readRawBytes(length: number): number {
    const offset = __vela_native('deserialize', BYTES, this, +length);
    if (offset === undefined) throw new Error('ReadRawBytes() failed');
    return offset as number;
  }
}

likeTemplate(Deserializer);
