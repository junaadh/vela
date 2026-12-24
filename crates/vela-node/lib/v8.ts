// Ported from Node.js v26.12.1, lib/v8.js (MIT: see crates/vela-node/LICENSE).

import { Buffer } from 'node:buffer';
import { FastBuffer } from 'node:internal/buffer';
import { Deserializer, Serializer } from 'node:internal/serdes';
import { inspect } from 'node:internal/util/inspect';
import { validateString } from 'node:internal/validators';
import { heapStatistics } from 'vela:node/process';
import promiseHooks from 'node:internal/promise_hooks';

const {
  BigInt64Array,
  BigUint64Array,
  DataView,
  Error,
  Float16Array,
  Float32Array,
  Float64Array,
  Int16Array,
  Int32Array,
  Int8Array,
  ObjectPrototypeToString,
  Uint16Array,
  Uint32Array,
  Uint8Array,
  Uint8ClampedArray,
} = primordials;

export { Deserializer, Serializer };

Serializer.prototype._getDataCloneError = Error;

/** Reads raw bytes from the deserializer's internal buffer. */
Deserializer.prototype.readRawBytes = function readRawBytes(this: Deserializer, length: number): Buffer {
  const offset = this._readRawBytes(length);
  // `this.buffer` can be a Buffer or a plain Uint8Array, so just calling
  // `.slice()` doesn't work.
  return new FastBuffer(this.buffer.buffer as ArrayBuffer, this.buffer.byteOffset + offset, length) as Buffer;
};

function arrayBufferViewTypeToIndex(abView: object): number {
  const type = ObjectPrototypeToString(abView);
  if (type === '[object Int8Array]') return 0;
  if (type === '[object Uint8Array]') return 1;
  if (type === '[object Uint8ClampedArray]') return 2;
  if (type === '[object Int16Array]') return 3;
  if (type === '[object Uint16Array]') return 4;
  if (type === '[object Int32Array]') return 5;
  if (type === '[object Uint32Array]') return 6;
  if (type === '[object Float32Array]') return 7;
  if (type === '[object Float64Array]') return 8;
  if (type === '[object DataView]') return 9;
  // Index 10 is FastBuffer.
  if (type === '[object BigInt64Array]') return 11;
  if (type === '[object BigUint64Array]') return 12;
  if (type === '[object Float16Array]') return 13;
  return -1;
}

interface ViewConstructor {
  readonly BYTES_PER_ELEMENT?: number;
  new (buffer: ArrayBufferLike, offset: number, length: number): ArrayBufferView;
}

function arrayBufferViewIndexToType(index: number): ViewConstructor | undefined {
  if (index === 0) return Int8Array;
  if (index === 1) return Uint8Array;
  if (index === 2) return Uint8ClampedArray;
  if (index === 3) return Int16Array;
  if (index === 4) return Uint16Array;
  if (index === 5) return Int32Array;
  if (index === 6) return Uint32Array;
  if (index === 7) return Float32Array;
  if (index === 8) return Float64Array;
  if (index === 9) return DataView;
  if (index === 10) return FastBuffer as ViewConstructor;
  if (index === 11) return BigInt64Array;
  if (index === 12) return BigUint64Array;
  if (index === 13) return Float16Array;
  return undefined;
}

export class DefaultSerializer extends Serializer {
  constructor() {
    super();

    this._setTreatArrayBufferViewsAsHostObjects(true);
  }

  /** Used to write some kind of host object, i.e. an object that is created by native C++ bindings. */
  override _writeHostObject(object: object): void {
    const abView = object as ArrayBufferView;
    // Keep track of how to handle different ArrayBufferViews. The default
    // Serializer for Node does not use the V8 methods for serializing those
    // objects because Node's `Buffer` objects use pooled allocation in many
    // cases, and their underlying `ArrayBuffer`s would show up in the
    // serialization. Because a) those may contain sensitive data and the user
    // may not be aware of that and b) they are often much larger than the
    // `Buffer` itself, custom serialization is applied.
    let i = 10;  // FastBuffer
    if (abView.constructor !== Buffer) {
      i = arrayBufferViewTypeToIndex(abView);
      if (i === -1) {
        throw new (this._getDataCloneError as ErrorConstructor)(
          `Unserializable host object: ${inspect(abView)}`);
      }
    }
    this.writeUint32(i);
    this.writeUint32(abView.byteLength);
    this.writeRawBytes(new Uint8Array(abView.buffer, abView.byteOffset, abView.byteLength));
  }
}

export class DefaultDeserializer extends Deserializer {
  /** Used to read some kind of host object, i.e. an object that is created by native C++ bindings. */
  override _readHostObject(): object {
    const typeIndex = this.readUint32();
    const ctor = arrayBufferViewIndexToType(typeIndex) as ViewConstructor;
    const byteLength = this.readUint32();
    const byteOffset = this._readRawBytes(byteLength);
    const BYTES_PER_ELEMENT = ctor.BYTES_PER_ELEMENT || 1;

    const offset = this.buffer.byteOffset + byteOffset;
    if (offset % BYTES_PER_ELEMENT === 0) {
      return new ctor(this.buffer.buffer, offset, byteLength / BYTES_PER_ELEMENT);
    }
    // Copy to an aligned buffer first.
    const buffer_copy = Buffer.allocUnsafe(byteLength);
    buffer_copy.set(new Uint8Array(this.buffer.buffer, this.buffer.byteOffset + byteOffset, byteLength));
    return new ctor(buffer_copy.buffer, buffer_copy.byteOffset, byteLength / BYTES_PER_ELEMENT);
  }
}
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
