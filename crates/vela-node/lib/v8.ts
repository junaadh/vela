// Ported from Node.js v26.12.1, lib/v8.js (MIT: see crates/vela-node/LICENSE).

import { Buffer } from 'node:buffer';
import { structuredClone } from 'node:internal/structured_clone';
import { codes } from 'node:internal/errors';
import { validateString } from 'node:internal/validators';

const {
  ArrayIsArray,
  Error,
  JSONParse,
  JSONStringify,
  ObjectKeys,
  Uint8Array,
} = primordials;

const {
  ERR_INVALID_ARG_TYPE,
} = codes;

// Simple tagged serialization format supporting JS primitives, Objects, Arrays,
// Buffers, TypedArrays, Date, RegExp, Map, Set, BigInt, undefined, NaN, Infinity.
function encodeValue(val: unknown): unknown {
  if (val === undefined) return { $t: 'undef' };
  if (typeof val === 'number') {
    if (Number.isNaN(val)) return { $t: 'num', v: 'NaN' };
    if (val === Infinity) return { $t: 'num', v: 'Inf' };
    if (val === -Infinity) return { $t: 'num', v: '-Inf' };
    if (Object.is(val, -0)) return { $t: 'num', v: '-0' };
    return val;
  }
  if (typeof val === 'bigint') return { $t: 'bigint', v: val.toString() };
  if (val === null || typeof val !== 'object') return val;
  if (val instanceof Date) return { $t: 'date', v: val.getTime() };
  if (val instanceof RegExp) return { $t: 'regexp', s: val.source, f: val.flags };
  if (Buffer.isBuffer(val)) return { $t: 'buf', v: val.toString('base64') };
  if (ArrayBuffer.isView(val)) {
    const b = Buffer.from(val.buffer, val.byteOffset, val.byteLength);
    return { $t: 'ta', c: val.constructor.name, v: b.toString('base64') };
  }
  if (val instanceof ArrayBuffer) {
    return { $t: 'ab', v: Buffer.from(val).toString('base64') };
  }
  if (val instanceof Map) {
    const entries: unknown[] = [];
    val.forEach((v, k) => entries.push([encodeValue(k), encodeValue(v)]));
    return { $t: 'map', v: entries };
  }
  if (val instanceof Set) {
    const items: unknown[] = [];
    val.forEach((v) => items.push(encodeValue(v)));
    return { $t: 'set', v: items };
  }
  if (val instanceof Error) {
    return { $t: 'err', name: val.name, message: val.message, stack: val.stack };
  }
  if (ArrayIsArray(val)) {
    return val.map(encodeValue);
  }
  const obj: Record<string, unknown> = {};
  const keys = ObjectKeys(val);
  for (let i = 0; i < keys.length; i++) {
    const k = keys[i];
    obj[k] = encodeValue((val as Record<string, unknown>)[k]);
  }
  return { $t: 'obj', v: obj };
}

function decodeValue(node: unknown): unknown {
  if (node === null || typeof node !== 'object') return node;
  if (ArrayIsArray(node)) return node.map(decodeValue);
  const rec = node as Record<string, unknown>;
  switch (rec.$t) {
    case 'undef': return undefined;
    case 'num':
      if (rec.v === 'NaN') return NaN;
      if (rec.v === 'Inf') return Infinity;
      if (rec.v === '-Inf') return -Infinity;
      if (rec.v === '-0') return -0;
      return Number(rec.v);
    case 'bigint': return BigInt(rec.v as string);
    case 'date': return new Date(rec.v as number);
    case 'regexp': return new RegExp(rec.s as string, rec.f as string);
    case 'buf': return Buffer.from(rec.v as string, 'base64');
    case 'ab': {
      const b = Buffer.from(rec.v as string, 'base64');
      const ab = new ArrayBuffer(b.length);
      new Uint8Array(ab).set(b);
      return ab;
    }
    case 'ta': {
      const b = Buffer.from(rec.v as string, 'base64');
      const ab = new ArrayBuffer(b.length);
      new Uint8Array(ab).set(b);
      const Ctor = (globalThis as Record<string, unknown>)[rec.c as string] as (new (ab: ArrayBuffer) => ArrayBufferView) | undefined;
      return Ctor ? new Ctor(ab) : new Uint8Array(ab);
    }
    case 'map': {
      const m = new Map();
      const entries = rec.v as Array<[unknown, unknown]>;
      for (let i = 0; i < entries.length; i++) {
        m.set(decodeValue(entries[i][0]), decodeValue(entries[i][1]));
      }
      return m;
    }
    case 'set': {
      const s = new Set();
      const items = rec.v as unknown[];
      for (let i = 0; i < items.length; i++) {
        s.add(decodeValue(items[i]));
      }
      return s;
    }
    case 'err': {
      const err = new Error(rec.message as string);
      err.name = rec.name as string;
      if (typeof rec.stack === 'string') err.stack = rec.stack;
      return err;
    }
    case 'obj': {
      const src = rec.v as Record<string, unknown>;
      const out: Record<string, unknown> = {};
      const keys = ObjectKeys(src);
      for (let i = 0; i < keys.length; i++) {
        out[keys[i]] = decodeValue(src[keys[i]]);
      }
      return out;
    }
    default:
      return node;
  }
}

export class Serializer {
  #chunks: Buffer[] = [];

  writeHeader(): void {
    this.#chunks.push(Buffer.from([0xff, 0x0f]));
  }

  writeValue(value: unknown): boolean {
    const json = JSONStringify(encodeValue(structuredClone(value)));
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
    return decodeValue(JSONParse(str));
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
  return {
    total_heap_size: 16 * 1024 * 1024,
    total_heap_size_executable: 0,
    total_physical_size: 16 * 1024 * 1024,
    total_available_size: 128 * 1024 * 1024,
    used_heap_size: 4 * 1024 * 1024,
    heap_size_limit: 512 * 1024 * 1024,
    malloced_memory: 0,
    peak_malloced_memory: 0,
    does_zap_garbage: 0,
    number_of_native_contexts: 1,
    number_of_detached_contexts: 0,
    total_global_handles_size: 0,
    used_global_handles_size: 0,
    external_memory: 0,
  };
}

export function getHeapSpaceStatistics(): Array<Record<string, unknown>> {
  return [
    {
      space_name: 'new_space',
      space_size: 4 * 1024 * 1024,
      space_used_size: 1 * 1024 * 1024,
      space_available_size: 3 * 1024 * 1024,
      physical_space_size: 4 * 1024 * 1024,
    },
    {
      space_name: 'old_space',
      space_size: 12 * 1024 * 1024,
      space_used_size: 3 * 1024 * 1024,
      space_available_size: 9 * 1024 * 1024,
      physical_space_size: 12 * 1024 * 1024,
    },
  ];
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
  startupSnapshot,
};

export { v8Exports as 'module.exports' };
export default v8Exports;
