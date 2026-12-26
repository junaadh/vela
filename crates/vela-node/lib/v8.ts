// Ported from Node.js v26.12.1, lib/v8.js (MIT: see crates/vela-node/LICENSE).

import { Buffer } from 'node:buffer';
import { FastBuffer } from 'node:internal/buffer';
import { getValidatedPath } from 'node:internal/fs/utils';
import { getHeapSnapshotOptions, HeapSnapshotStream, type HeapSnapshotOptions } from 'node:internal/heap_utils';
import { Deserializer, Serializer } from 'node:internal/serdes';
import { inspect } from 'node:internal/util/inspect';
import { getOptionValue } from 'node:internal/options';
import { setExposeGC } from 'node:internal/gc';
import { validateString, validateUint32 } from 'node:internal/validators';
import { allowNativesSyntax, heapStatistics } from 'vela:node/process';
import { takeHeapSnapshot, triggerHeapSnapshot } from 'vela:node/heap_utils';
import { heapSpaces, snapshotNearHeapLimit } from 'vela:node/report';
import { ignoreCollections, listenToCollections, type GarbageCollection, type HeapSizes } from 'vela:node/collections';
import promiseHooks from 'node:internal/promise_hooks';

const {
  ArrayPrototypePush,
  BigInt64Array,
  BigUint64Array,
  DataView,
  DateNow,
  Error,
  Float16Array,
  Float32Array,
  Float64Array,
  Int16Array,
  Int32Array,
  Int8Array,
  ObjectPrototypeToString,
  RegExpPrototypeExec,
  RegExpPrototypeSymbolSplit,
  SafeArrayIterator,
  StringPrototypeReplaceAll,
  SymbolDispose,
  Uint16Array,
  Uint32Array,
  Uint8Array,
  Uint8ClampedArray,
} = primordials;

export { Deserializer, Serializer };

/** Writes a snapshot of the heap to a file, and returns the file's name. */
export function writeHeapSnapshot(filename?: string | Uint8Array | URL, options?: HeapSnapshotOptions): string | Uint8Array {
  const path = filename === undefined ? undefined : getValidatedPath(filename);
  const optionArray = getHeapSnapshotOptions(options);
  return triggerHeapSnapshot(path, optionArray);
}

let heapSnapshotNearHeapLimitCallbackAdded = false;
/** Writes up to `limit` snapshots when the heap is full, before that ends the program. */
export function setHeapSnapshotNearHeapLimit(limit: number): void {
  validateUint32(limit, 'limit', true);
  if (heapSnapshotNearHeapLimitCallbackAdded ||
      getOptionValue('--heapsnapshot-near-heap-limit') as number > 0
  ) {
    return;
  }
  heapSnapshotNearHeapLimitCallbackAdded = true;
  snapshotNearHeapLimit(limit, true);
}

/** A stream of a snapshot of the heap. */
export function getHeapSnapshot(options?: HeapSnapshotOptions): HeapSnapshotStream {
  const optionArray = getHeapSnapshotOptions(options);
  return new HeapSnapshotStream(takeHeapSnapshot(optionArray));
}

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
  // V8's flags are in it.
  return allowNativesSyntax() ? 0x56454c42 : 0x56454c41;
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
const HEAP_SPACES = heapSpaces();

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

// What a GCProfiler says of the heap: V8's numbers, by the names node_v8.cc gives them.
function profiledHeap({ total, used, external }: HeapSizes, limit: number) {
  const heapSpaceStatistics: Array<Record<string, unknown>> = [];
  for (let i = 0; i < HEAP_SPACES.length; i++) {
    const whole = HEAP_SPACES[i] === 'old_space';
    ArrayPrototypePush(heapSpaceStatistics, {
      spaceName: HEAP_SPACES[i],
      spaceSize: whole ? total : 0,
      spaceUsedSize: whole ? used : 0,
      spaceAvailableSize: whole ? total - used : 0,
      physicalSpaceSize: whole ? total : 0,
    });
  }
  return {
    heapStatistics: {
      totalHeapSize: total,
      totalHeapSizeExecutable: 0,
      totalPhysicalSize: total,
      totalAvailableSize: limit - used,
      totalGlobalHandlesSize: 0,
      usedGlobalHandlesSize: 0,
      usedHeapSize: used,
      heapSizeLimit: limit,
      mallocedMemory: 0,
      externalMemory: external,
      peakMallocedMemory: 0,
    },
    heapSpaceStatistics,
  };
}

/** The profile of a GCProfiler that runs. */
interface GCProfile {
  startTime: number;
  collections: GarbageCollection[];
  listener: (collection: GarbageCollection) => void;
}

export class GCProfiler {
  #profiler: GCProfile | null = null;

  start(): void {
    if (this.#profiler) return;
    const collections: GarbageCollection[] = [];
    const listener = (collection: GarbageCollection): void => {
      ArrayPrototypePush(collections, collection);
    };
    this.#profiler = { startTime: DateNow(), collections, listener };
    listenToCollections(listener);
  }

  stop(): object | undefined {
    if (!this.#profiler) return undefined;
    const { startTime, collections, listener } = this.#profiler;
    this.#profiler = null;
    ignoreCollections(listener);
    const { 5: limit } = heapStatistics();
    const statistics: object[] = [];
    for (let i = 0; i < collections.length; i++) {
      const { took, before, after } = collections[i];
      ArrayPrototypePush(statistics, {
        // Vela's collector has one kind: all of the heap.
        gcType: 'MarkSweepCompact',
        beforeGC: profiledHeap(before, limit),
        cost: took / 1e3,
        afterGC: profiledHeap(after, limit),
      });
    }
    return { version: 1, startTime, statistics, endTime: DateNow() };
  }

  [SymbolDispose](): void {
    this.stop();
  }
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
  // Of V8's flags two mean something here. V8 takes `_` for `-`, and `no` with and without one.
  for (const flag of new SafeArrayIterator(RegExpPrototypeSymbolSplit(/\s+/, flags))) {
    const match = RegExpPrototypeExec(/^--?(no-?)?(allow-natives-syntax|expose-gc)$/, StringPrototypeReplaceAll(flag, '_', '-'));
    if (match === null) continue;
    const on = match[1] === undefined;
    if (match[2] === 'expose-gc') setExposeGC(on);
    else allowNativesSyntax(on);
  }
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
  getHeapSnapshot,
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
  writeHeapSnapshot,
  promiseHooks,
  startupSnapshot,
  setHeapSnapshotNearHeapLimit,
  GCProfiler,
};

export { v8Exports as 'module.exports' };
export default v8Exports;
