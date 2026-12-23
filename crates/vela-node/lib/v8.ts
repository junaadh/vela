// Ported from Node.js v26.12.1, lib/v8.js (MIT: see crates/vela-node/LICENSE).

import { Buffer } from 'node:buffer';
import { codes } from 'node:internal/errors';
import { builtinKind, cloneLabel, isUncloneable, snapshotMap, snapshotSet } from 'node:internal/structured_clone';
import { receiveShared } from 'node:internal/atomics';
import { isSharedArrayBuffer } from 'node:internal/util/types';
import { validateString } from 'node:internal/validators';
import { heapStatistics } from 'vela:node/process';
import promiseHooks from 'node:internal/promise_hooks';

const {
  ArrayIsArray,
  ArrayPrototypePush,
  BigIntPrototypeValueOf,
  Boolean,
  BooleanPrototypeValueOf,
  DatePrototypeGetTime,
  Error,
  EvalError,
  JSONParse,
  JSONStringify,
  Number,
  NumberIsFinite,
  NumberPrototypeValueOf,
  ObjectDefineProperty,
  ObjectGetOwnPropertyDescriptor,
  ObjectIs,
  ObjectKeys,
  RangeError,
  ReferenceError,
  ReflectGet,
  RegExpPrototypeGetFlags,
  RegExpPrototypeGetSource,
  SafeMap,
  String,
  StringPrototypeValueOf,
  SyntaxError,
  TypeError,
  URIError,
  Uint8Array,
} = primordials;

const {
  ERR_INVALID_ARG_TYPE,
} = codes;

// JSON, with what JSON lacks as tagged records: undefined, the odd numbers, BigInt, Date,
// RegExp, Map, Set, buffers, errors. Each object has a number, in the order it is first
// met; met again (shared, or a cycle), it is a `ref` to that number.
interface Tagged {
  $t: string;
  [field: string]: unknown;
}

const errorClasses: Record<string, ErrorConstructor | null | undefined> = {
  __proto__: null,
  EvalError,
  RangeError,
  ReferenceError,
  SyntaxError,
  TypeError,
  URIError,
};

function bytesOf(val: ArrayBufferView): string {
  return Buffer.from(val.buffer, val.byteOffset, val.byteLength).toString('base64');
}

/** Makes the error for a value that cannot be cloned: `Serializer.prototype._getDataCloneError`. */
type CloneError = (message: string) => Error;

/** What a serializer decides about the values it writes. */
interface CloneHost {
  refuse: CloneError;
  /** The number that stands for a buffer: `Serializer.prototype._getSharedArrayBufferId`. */
  share: ((buffer: SharedArrayBuffer) => number) | undefined;
}

function encodeValue(val: unknown, seen: Map<object, number>, host: CloneHost): unknown {
  if (typeof val === 'function' || typeof val === 'symbol') {
    throw host.refuse(`${String(val)} could not be cloned.`);
  }
  if (val === undefined) return { $t: 'undef' };
  if (typeof val === 'number') {
    return NumberIsFinite(val) && !ObjectIs(val, -0) ? val : { $t: 'num', v: ObjectIs(val, -0) ? '-0' : String(val) };
  }
  if (typeof val === 'bigint') return { $t: 'bigint', v: val.toString() };
  if (val === null || typeof val !== 'object') return val;
  const met = seen.get(val);
  if (met !== undefined) return { $t: 'ref', v: met };
  seen.set(val, seen.size);
  const kind = builtinKind(val);
  if (kind === 'array') {
    const items: unknown[] = [];
    // By index: `map` would leave a hole, which JSON makes null.
    const array = val as unknown[];
    for (let i = 0; i < array.length; i++) {
      ArrayPrototypePush(items, i in array ? encodeValue(array[i], seen, host) : { $t: 'hole' });
    }
    return items;
  }
  if (kind === 'date') return { $t: 'date', v: DatePrototypeGetTime(val as Date) };
  if (kind === 'regexp') return { $t: 'regexp', s: RegExpPrototypeGetSource(val as RegExp), f: RegExpPrototypeGetFlags(val as RegExp) };
  if (kind === 'boolean') return { $t: 'box', v: encodeValue(BooleanPrototypeValueOf(val as Boolean), seen, host) };
  if (kind === 'number') return { $t: 'box', v: encodeValue(NumberPrototypeValueOf(val as Number), seen, host) };
  if (kind === 'string') return { $t: 'box', v: encodeValue(StringPrototypeValueOf(val as String), seen, host) };
  if (kind === 'bigint') return { $t: 'box', v: encodeValue(BigIntPrototypeValueOf(val as BigInt), seen, host) };
  if (kind === 'view') {
    const view = val as ArrayBufferView;
    const buffer: unknown = view.buffer;
    if (isSharedArrayBuffer(buffer)) {
      return { $t: 'sv', c: view.constructor.name, b: encodeValue(buffer, seen, host), o: view.byteOffset, l: view.byteLength };
    }
    if (Buffer.isBuffer(view)) return { $t: 'buf', v: view.toString('base64') };
    return { $t: 'ta', c: view.constructor.name, v: bytesOf(view) };
  }
  if (kind === 'arraybuffer') return { $t: 'ab', v: Buffer.from(val as ArrayBuffer).toString('base64') };
  if (kind === 'map') {
    const entries: unknown[] = [];
    const pairs = snapshotMap(val as Map<unknown, unknown>);
    for (let i = 0; i < pairs.length; i++) {
      ArrayPrototypePush(entries, [encodeValue(pairs[i][0], seen, host), encodeValue(pairs[i][1], seen, host)]);
    }
    return { $t: 'map', v: entries };
  }
  if (kind === 'set') {
    const items: unknown[] = [];
    const values = snapshotSet(val as Set<unknown>);
    for (let i = 0; i < values.length; i++) ArrayPrototypePush(items, encodeValue(values[i], seen, host));
    return { $t: 'set', v: items };
  }
  if (kind === 'error') {
    const err = val as Error;
    const cause = ObjectGetOwnPropertyDescriptor(err, 'cause');
    const message = ObjectGetOwnPropertyDescriptor(err, 'message');
    const ownStack = ObjectGetOwnPropertyDescriptor(err, 'stack');
    const stack = ownStack === undefined ? undefined : err.stack;
    return {
      $t: 'err',
      name: err.name,
      message: message === undefined ? undefined : String(message.value),
      stack: typeof stack === 'string' ? stack : undefined,
      cause: cause === undefined ? undefined : [encodeValue(cause.value, seen, host)],
    };
  }
  if (kind === 'shared') {
    // The buffer itself is not written.
    if (host.share === undefined) throw host.refuse('#<SharedArrayBuffer> could not be cloned.');
    return { $t: 'sab', v: host.share(val as SharedArrayBuffer) };
  }
  if (isUncloneable(val, kind)) throw host.refuse(`${cloneLabel(val)} could not be cloned.`);
  const obj: Record<string, unknown> = { __proto__: null };
  const keys = ObjectKeys(val);
  for (let i = 0; i < keys.length; i++) {
    obj[keys[i]] = encodeValue(ReflectGet(val, keys[i]), seen, host);
  }
  return { $t: 'obj', v: obj };
}

function arrayBufferOf(base64: unknown): ArrayBuffer {
  const bytes = Buffer.from(String(base64), 'base64');
  const out = new ArrayBuffer(bytes.length);
  new Uint8Array(out).set(bytes);
  return out;
}

interface ViewConstructor {
  readonly BYTES_PER_ELEMENT?: number;
  new (buffer: ArrayBuffer, offset: number, length: number): ArrayBufferView;
}

function decodeValue(node: unknown, seen: object[]): unknown {
  if (node === null || typeof node !== 'object') return node;
  const met = <T extends object>(object: T): T => {
    ArrayPrototypePush(seen, object);
    return object;
  };
  if (ArrayIsArray(node)) {
    const out: unknown[] = met([]);
    out.length = node.length;
    for (let i = 0; i < node.length; i++) {
      const item = node[i] as Tagged | null;
      if (item === null || typeof item !== 'object' || item.$t !== 'hole') out[i] = decodeValue(item, seen);
    }
    return out;
  }
  const rec = node as Tagged;
  switch (rec.$t) {
    case 'undef': return undefined;
    case 'num': return Number(rec.v);
    case 'bigint': return BigInt(String(rec.v));
    case 'ref': return seen[Number(rec.v)];
    // A date that is not valid is null in JSON.
    case 'date': return met(new Date(rec.v === null ? NaN : Number(rec.v)));
    case 'regexp': return met(new RegExp(String(rec.s), String(rec.f)));
    case 'box': return met(Object(decodeValue(rec.v, seen)) as object);
    case 'buf': return met(Buffer.from(String(rec.v), 'base64'));
    case 'ab': return met(arrayBufferOf(rec.v));
    case 'ta': {
      const Ctor = ReflectGet(globalThis, String(rec.c)) as (new (ab: ArrayBuffer) => ArrayBufferView) | undefined;
      const bytes = arrayBufferOf(rec.v);
      return met(Ctor ? new Ctor(bytes) : new Uint8Array(bytes));
    }
    case 'sab': return met(receiveShared(Number(rec.v)));
    case 'sv': {
      // Numbered before its buffer, as it was written.
      const at = seen.length;
      met(rec);
      const buffer = decodeValue(rec.b, seen) as ArrayBuffer;
      const Ctor = ReflectGet(globalThis, String(rec.c)) as ViewConstructor;
      const view = new Ctor(buffer, Number(rec.o), Number(rec.l) / (Ctor.BYTES_PER_ELEMENT ?? 1));
      seen[at] = view;
      return view;
    }
    case 'map': {
      const out = met(new Map<unknown, unknown>());
      const entries = rec.v as Array<[unknown, unknown]>;
      for (let i = 0; i < entries.length; i++) {
        const key = decodeValue(entries[i][0], seen);
        out.set(key, decodeValue(entries[i][1], seen));
      }
      return out;
    }
    case 'set': {
      const out = met(new Set<unknown>());
      const items = rec.v as unknown[];
      for (let i = 0; i < items.length; i++) out.add(decodeValue(items[i], seen));
      return out;
    }
    case 'err': {
      const name = String(rec.name);
      const ErrorClass = errorClasses[name] ?? Error;
      const err = met(rec.message === undefined ? new ErrorClass() : new ErrorClass(String(rec.message)));
      if (err.name !== name) err.name = name;
      err.stack = typeof rec.stack === 'string' ? rec.stack : undefined;
      if (ArrayIsArray(rec.cause)) {
        ObjectDefineProperty(err, 'cause', {
          __proto__: null,
          value: decodeValue(rec.cause[0], seen),
          writable: true,
          enumerable: false,
          configurable: true,
        });
      }
      return err;
    }
    default: {
      const out: Record<string, unknown> = met({});
      const fields = rec.v as Record<string, unknown>;
      const keys = ObjectKeys(fields);
      for (let i = 0; i < keys.length; i++) out[keys[i]] = decodeValue(fields[keys[i]], seen);
      return out;
    }
  }
}

export class Serializer {
  declare _getDataCloneError: CloneError;
  declare _getSharedArrayBufferId?: (buffer: SharedArrayBuffer) => number;
  #chunks: Buffer[] = [];

  writeHeader(): void {
    this.#chunks.push(Buffer.from([0xff, 0x0f]));
  }

  writeValue(value: unknown): boolean {
    // Encode the live value. `structuredClone` turns a Buffer into a Uint8Array,
    // and Node's serializer keeps a Buffer a Buffer.
    const json = JSONStringify(encodeValue(value, new SafeMap(), {
      refuse: this._getDataCloneError,
      share: this._getSharedArrayBufferId,
    }));
    const buf = Buffer.from(json, 'utf8');
    const len = Buffer.alloc(4);
    len.writeUInt32BE(buf.length, 0);
    this.#chunks.push(len, buf);
    return true;
  }

  writeUint32(value: number): void {
    const b = Buffer.alloc(4);
    b.writeUInt32LE(value >>> 0, 0);
    this.#chunks.push(b);
  }

  writeUint64(hi: number, lo: number): void {
    const b = Buffer.alloc(8);
    b.writeUInt32LE(lo >>> 0, 0);
    b.writeUInt32LE(hi >>> 0, 4);
    this.#chunks.push(b);
  }

  writeDouble(value: number): void {
    const b = Buffer.alloc(8);
    b.writeDoubleLE(value, 0);
    this.#chunks.push(b);
  }

  writeRawBytes(buffer: ArrayBufferView): void {
    this.#chunks.push(Buffer.from(buffer.buffer, buffer.byteOffset, buffer.byteLength));
  }

  releaseBuffer(): Buffer {
    const out = Buffer.concat(this.#chunks);
    this.#chunks = [];
    return out;
  }
}

Serializer.prototype._getDataCloneError = Error;

export class DefaultSerializer extends Serializer {}

export class Deserializer {
  #buf: Buffer;
  #offset = 0;

  constructor(buffer: ArrayBufferView) {
    if (!ArrayBuffer.isView(buffer)) {
      throw new ERR_INVALID_ARG_TYPE('buffer', ['Buffer', 'TypedArray', 'DataView'], buffer);
    }
    this.#buf = Buffer.from(buffer.buffer, buffer.byteOffset, buffer.byteLength);
  }

  readHeader(): boolean {
    if (this.#buf.length - this.#offset < 2 || this.#buf[this.#offset] !== 0xff) {
      throw new Error('Unable to deserialize cloned data.');
    }
    this.#offset += 2;
    return true;
  }

  readValue(): unknown {
    if (this.#buf.length - this.#offset < 4) {
      throw new Error('Unable to deserialize cloned data.');
    }
    const len = this.#buf.readUInt32BE(this.#offset);
    this.#offset += 4;
    if (this.#buf.length - this.#offset < len) {
      throw new Error('Unable to deserialize cloned data.');
    }
    const str = this.#buf.toString('utf8', this.#offset, this.#offset + len);
    this.#offset += len;
    return decodeValue(JSONParse(str), []);
  }

  readUint32(): number {
    const v = this.#buf.readUInt32LE(this.#offset);
    this.#offset += 4;
    return v;
  }

  readUint64(): [number, number] {
    const lo = this.#buf.readUInt32LE(this.#offset);
    const hi = this.#buf.readUInt32LE(this.#offset + 4);
    this.#offset += 8;
    return [hi, lo];
  }

  readDouble(): number {
    const v = this.#buf.readDoubleLE(this.#offset);
    this.#offset += 8;
    return v;
  }

  readRawBytes(length: number): Buffer {
    const slice = this.#buf.subarray(this.#offset, this.#offset + length);
    this.#offset += length;
    return Buffer.from(slice);
  }
}

export class DefaultDeserializer extends Deserializer {}

export function serialize(value: unknown): Buffer {
  const ser = new DefaultSerializer();
  ser.writeHeader();
  ser.writeValue(value);
  return ser.releaseBuffer();
}

export function deserialize(buffer: ArrayBufferView): unknown {
  const der = new DefaultDeserializer(buffer);
  der.readHeader();
  return der.readValue();
}

export function cachedDataVersionTag(): number {
  return 0x56454c41;
}

export function getHeapStatistics(): Record<string, number> {
  const { 0: total, 1: used, 2: external, 4: allocated, 5: limit } = heapStatistics();
  return {
    total_heap_size: total,
    total_heap_size_executable: 0,
    total_physical_size: total,
    total_available_size: limit - used,
    used_heap_size: used,
    heap_size_limit: limit,
    malloced_memory: 0,
    peak_malloced_memory: 0,
    does_zap_garbage: 0,
    number_of_native_contexts: 1,
    number_of_detached_contexts: 0,
    total_global_handles_size: 0,
    used_global_handles_size: 0,
    external_memory: external,
    total_allocated_bytes: allocated,
  };
}

// V8's spaces. Vela's heap is one: all of it is in `old_space`.
const HEAP_SPACES = [
  'read_only_space', 'new_space', 'old_space', 'code_space', 'shared_space', 'trusted_space',
  'shared_trusted_space', 'new_large_object_space', 'large_object_space', 'code_large_object_space',
  'shared_large_object_space', 'shared_trusted_large_object_space', 'trusted_large_object_space',
];

export function getHeapSpaceStatistics(): Array<Record<string, unknown>> {
  const { 0: total, 1: used } = heapStatistics();
  const spaces: Array<Record<string, unknown>> = [];
  for (let i = 0; i < HEAP_SPACES.length; i++) {
    const whole = HEAP_SPACES[i] === 'old_space';
    spaces.push({
      space_name: HEAP_SPACES[i],
      space_size: whole ? total : 0,
      space_used_size: whole ? used : 0,
      space_available_size: whole ? total - used : 0,
      physical_space_size: whole ? total : 0,
    });
  }
  return spaces;
}

export function getHeapCodeStatistics(): Record<string, number> {
  return {
    code_and_metadata_size: 0,
    bytecode_and_metadata_size: 0,
    external_script_source_size: 0,
    cpu_profiler_metadata_size: 0,
  };
}

export function setFlagsFromString(flags: string): void {
  validateString(flags, 'flags');
}

export const startupSnapshot = {
  isBuildingSnapshot(): boolean {
    return false;
  },
  addSerializeCallback(): void {},
  addDeserializeCallback(): void {},
  setDeserializeMainFunction(): void {},
};

const v8Exports = {
  cachedDataVersionTag,
  getHeapStatistics,
  getHeapSpaceStatistics,
  getHeapCodeStatistics,
  setFlagsFromString,
  Serializer,
  Deserializer,
  DefaultSerializer,
  DefaultDeserializer,
  serialize,
  deserialize,
  promiseHooks,
  startupSnapshot,
};

export { v8Exports as 'module.exports' };
export default v8Exports;
