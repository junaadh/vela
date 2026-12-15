// WHATWG HTML structuredClone() implementation for Vela.

import { DOMException } from 'node:internal/per_context/domexception';
import { cloneBlob, isBlob } from 'node:internal/blob';
import { cloneX509Certificate, isX509Certificate } from 'node:internal/crypto/x509';
import { codes } from 'node:internal/errors';

const { ERR_INVALID_ARG_TYPE, ERR_MISSING_ARGS } = codes;

const {
  ArrayIsArray,
  ArrayBuffer,
  BigInt64Array,
  BigUint64Array,
  Boolean,
  DataView,
  Date,
  Error,
  EvalError,
  Float32Array,
  Float64Array,
  Int8Array,
  Int16Array,
  Int32Array,
  Map,
  Number,
  ObjectCreate,
  ObjectDefineProperty,
  ObjectGetOwnPropertyDescriptor,
  ObjectKeys,
  RangeError,
  ReferenceError,
  ReflectGet,
  RegExp,
  SafeMap,
  SafeSet,
  Set,
  String,
  SymbolIterator,
  SyntaxError,
  TypeError,
  Uint8Array,
  Uint8ClampedArray,
  Uint16Array,
  Uint32Array,
  URIError,
} = primordials;

export interface StructuredSerializeOptions {
  transfer?: Iterable<ArrayBuffer>;
}

function dataCloneError(message: string): DOMException {
  return new DOMException(message, 'DataCloneError');
}

function cloneArrayBuffer(src: ArrayBuffer, seen: Map<object, unknown>): ArrayBuffer {
  const existing = seen.get(src);
  if (existing !== undefined) {
    return existing as ArrayBuffer;
  }
  const copy = new ArrayBuffer(src.byteLength);
  new Uint8Array(copy).set(new Uint8Array(src));
  seen.set(src, copy);
  return copy;
}

function cloneTypedArray(
  val: ArrayBufferView,
  seen: Map<object, unknown>,
): ArrayBufferView {
  const buf = cloneArrayBuffer(val.buffer as ArrayBuffer, seen);
  const { byteOffset, byteLength } = val;
  if (val instanceof DataView) return new DataView(buf, byteOffset, byteLength);
  if (val instanceof Int8Array) return new Int8Array(buf, byteOffset, byteLength);
  if (val instanceof Uint8ClampedArray) return new Uint8ClampedArray(buf, byteOffset, byteLength);
  if (val instanceof Uint8Array) return new Uint8Array(buf, byteOffset, byteLength);
  if (val instanceof Int16Array) return new Int16Array(buf, byteOffset, byteLength / 2);
  if (val instanceof Uint16Array) return new Uint16Array(buf, byteOffset, byteLength / 2);
  if (val instanceof Int32Array) return new Int32Array(buf, byteOffset, byteLength / 4);
  if (val instanceof Uint32Array) return new Uint32Array(buf, byteOffset, byteLength / 4);
  if (val instanceof Float32Array) return new Float32Array(buf, byteOffset, byteLength / 4);
  if (val instanceof Float64Array) return new Float64Array(buf, byteOffset, byteLength / 8);
  if (val instanceof BigInt64Array) return new BigInt64Array(buf, byteOffset, byteLength / 8);
  if (val instanceof BigUint64Array) return new BigUint64Array(buf, byteOffset, byteLength / 8);
  return new Uint8Array(buf, byteOffset, byteLength);
}

function cloneError(err: Error, seen: Map<object, unknown>): Error {
  let out: Error;
  if (err instanceof DOMException) {
    out = new DOMException(err.message, err.name);
  } else if (err instanceof EvalError) {
    out = new EvalError(err.message);
  } else if (err instanceof RangeError) {
    out = new RangeError(err.message);
  } else if (err instanceof ReferenceError) {
    out = new ReferenceError(err.message);
  } else if (err instanceof SyntaxError) {
    out = new SyntaxError(err.message);
  } else if (err instanceof TypeError) {
    out = new TypeError(err.message);
  } else if (err instanceof URIError) {
    out = new URIError(err.message);
  } else {
    out = new Error(err.message);
  }
  seen.set(err, out);
  if (err.stack !== undefined) {
    ObjectDefineProperty(out, 'stack', {
      __proto__: null,
      value: err.stack,
      writable: true,
      enumerable: false,
      configurable: true,
    });
  }
  const causeDesc = ObjectGetOwnPropertyDescriptor(err, 'cause');
  if (causeDesc !== undefined && 'value' in causeDesc) {
    ObjectDefineProperty(out, 'cause', {
      __proto__: null,
      value: cloneValue(causeDesc.value, seen),
      writable: true,
      enumerable: false,
      configurable: true,
    });
  }
  return out;
}

function cloneValue(val: unknown, seen: Map<object, unknown>): unknown {
  if (val === null || val === undefined) return val;
  const t = typeof val;
  if (t === 'boolean' || t === 'number' || t === 'string' || t === 'bigint') {
    return val;
  }
  if (t === 'function' || t === 'symbol') {
    throw dataCloneError(`${t} could not be cloned.`);
  }

  const obj = val as object;
  if (seen.has(obj)) {
    return seen.get(obj);
  }

  if (isBlob(obj)) {
    const out = cloneBlob(obj);
    seen.set(obj, out);
    return out;
  }
  if (isX509Certificate(obj)) {
    const out = cloneX509Certificate(obj);
    seen.set(obj, out);
    return out;
  }
  if (obj instanceof Boolean) {
    const out = new Boolean(obj.valueOf());
    seen.set(obj, out);
    return out;
  }
  if (obj instanceof Number) {
    const out = new Number(obj.valueOf());
    seen.set(obj, out);
    return out;
  }
  if (obj instanceof String) {
    const out = new String(obj.valueOf());
    seen.set(obj, out);
    return out;
  }
  if (obj instanceof Date) {
    const out = new Date(obj.getTime());
    seen.set(obj, out);
    return out;
  }
  if (obj instanceof RegExp) {
    const out = new RegExp(obj.source, obj.flags);
    seen.set(obj, out);
    return out;
  }
  if (obj instanceof ArrayBuffer) {
    return cloneArrayBuffer(obj, seen);
  }
  if (ArrayBuffer.isView(obj)) {
    const out = cloneTypedArray(obj, seen);
    seen.set(obj, out);
    return out;
  }
  if (obj instanceof Map) {
    const out = new Map();
    seen.set(obj, out);
    obj.forEach((v, k) => {
      out.set(cloneValue(k, seen), cloneValue(v, seen));
    });
    return out;
  }
  if (obj instanceof Set) {
    const out = new Set();
    seen.set(obj, out);
    obj.forEach((v) => {
      out.add(cloneValue(v, seen));
    });
    return out;
  }
  if (obj instanceof Error) {
    return cloneError(obj, seen);
  }
  if (ArrayIsArray(obj)) {
    const out: unknown[] = new Array(obj.length);
    seen.set(obj, out);
    const keys = ObjectKeys(obj);
    for (let i = 0; i < keys.length; i++) {
      const k = keys[i];
      ObjectDefineProperty(out, k, {
        __proto__: null,
        value: cloneValue(ReflectGet(obj, k), seen),
        writable: true,
        enumerable: true,
        configurable: true,
      });
    }
    return out;
  }

  const out: Record<string, unknown> = ObjectCreate(Object.prototype);
  seen.set(obj, out);
  const keys = ObjectKeys(obj);
  for (let i = 0; i < keys.length; i++) {
    const k = keys[i];
    out[k] = cloneValue((obj as Record<string, unknown>)[k], seen);
  }
  return out;
}

declare function __vela_native(name: 'bufferDetach', buffer: ArrayBuffer): void;

export function structuredClone<T>(value: T, options?: StructuredSerializeOptions): T {
  if (arguments.length === 0) {
    throw new ERR_MISSING_ARGS('value');
  }
  const transferred: ArrayBuffer[] = [];
  if (options !== undefined && options !== null) {
    if (typeof options !== 'object') {
      const err = new ERR_INVALID_ARG_TYPE('options', 'Object', options);
      err.message = "Failed to execute 'structuredClone': Options cannot be converted to a dictionary";
      throw err;
    }
    if (options.transfer !== undefined) {
      if (
        options.transfer === null ||
        typeof options.transfer !== 'object' ||
        typeof ReflectGet(options.transfer, SymbolIterator) !== 'function'
      ) {
        const err = new ERR_INVALID_ARG_TYPE('options.transfer', 'Iterable', options.transfer);
        err.message = "Failed to execute 'structuredClone': transfer in Options cannot be converted to sequence.";
        throw err;
      }
      const seenTransfer = new SafeSet<unknown>();
      for (const item of options.transfer) {
        if (!(item instanceof ArrayBuffer)) {
          throw dataCloneError('Transfer list contains a non-transferable object.');
        }
        if (seenTransfer.has(item)) {
          throw dataCloneError('Transfer list contains duplicate ArrayBuffer.');
        }
        seenTransfer.add(item);
        transferred.push(item);
      }
    }
  }
  const seen = new SafeMap<object, unknown>();
  const cloned = cloneValue(value, seen) as T;
  for (let i = 0; i < transferred.length; i++) {
    __vela_native('bufferDetach', transferred[i]);
  }
  return cloned;
}
