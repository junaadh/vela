// Ported from Node.js v26.12.1, lib/internal/bench_runner/benchmarks_stream.js
// (MIT: see crates/vela-node/LICENSE).

import { Readable } from 'node:stream';
import { deserializeError, serializeError } from 'node:internal/error_serdes';
import { codes } from 'node:internal/errors';
import { isError } from 'node:internal/util';
import { isMap, isSet } from 'node:internal/util/types';
import { structuredClone } from 'node:internal/structured_clone';
import type { Params, Sample, SampleSummary, Skip } from 'node:internal/bench_runner/benchmark';

const {
  ArrayFrom,
  ArrayIsArray,
  ArrayPrototypePush,
  MapPrototypeClear,
  MapPrototypeEntries,
  MapPrototypeSet,
  ObjectDefineProperty,
  ObjectGetOwnPropertyDescriptor,
  ObjectGetOwnPropertyNames,
  ObjectGetPrototypeOf,
  ObjectKeys,
  ObjectPrototype,
  ObjectPrototypeHasOwnProperty,
  ObjectSetPrototypeOf,
  PromiseReject,
  PromiseResolve,
  PromiseWithResolvers,
  SafeMap,
  SetPrototypeAdd,
  SetPrototypeClear,
  SetPrototypeValues,
  Symbol,
} = primordials;
const { ERR_INVALID_STATE } = codes;

const kEmitMessage = Symbol('kEmitMessage');

/** The run, the file and the process a record belongs to. */
export interface RecordScope {
  __proto__?: null;
  runId: string;
  fileRunId: string | null;
  entryFile: string | null;
}

export interface Counts {
  __proto__?: null;
  completed: number;
  failed: number;
  skipped: number;
  total: number;
}

/** What the records say; which of it there is depends on their type. */
export interface RecordData extends RecordScope, Partial<Omit<Sample, 'detail'>> {
  benchId?: string;
  parentId?: string | null;
  name?: string;
  namePath?: string[];
  file?: string | null;
  line?: number;
  column?: number;
  tags?: string[];
  params?: Params;
  diagnosticChannels?: string[];
  /** How many to take in a plan, those taken in a result. */
  samples?: number | Sample[];
  warmup?: number;
  timeout?: number | null;
  yieldBetweenSamples?: boolean;
  selected?: boolean;
  skip?: Skip;
  error?: unknown;
  summary?: SampleSummary;
  phase?: string;
  index?: number;
  message?: unknown;
  level?: string;
  detail?: unknown;
  stream?: string;
  success?: boolean;
  counts?: Counts;
}

export interface RunSummary extends RecordData {
  success: boolean;
  counts: Counts;
  duration_ns: bigint;
  file: string | null;
}

export type RecordType =
  'bench:plan' | 'bench:start' | 'bench:sample' | 'bench:complete' | 'bench:diagnostic' | 'bench:summary';

export interface BenchRecord {
  type: RecordType;
  data: RecordData;
}

type Seen = Map<object, unknown>;

function hasValue(descriptor: PropertyDescriptor): boolean {
  return ObjectPrototypeHasOwnProperty(descriptor, 'value');
}

function repairError(source: Error, clone: unknown, seen: Seen): unknown {
  const serialized = deserializeError(serializeError(source));
  let sourceName: unknown;
  try {
    sourceName = source.name;
  } catch {
    // The serialized form already omits properties whose getters throw.
  }
  let repaired = clone;
  if (!isError(repaired) ||
      (sourceName !== undefined && repaired.name !== sourceName)) {
    repaired = serialized;
  }
  if (repaired === null || typeof repaired !== 'object') return repaired;
  seen.set(source, repaired);

  if (serialized !== null && typeof serialized === 'object') {
    const serializedKeys = ObjectGetOwnPropertyNames(serialized);
    for (let i = 0; i < serializedKeys.length; i++) {
      const key = serializedKeys[i];
      if (ObjectPrototypeHasOwnProperty(repaired, key)) continue;
      const descriptor = ObjectGetOwnPropertyDescriptor(serialized, key)!;
      ObjectSetPrototypeOf(descriptor, null);
      ObjectDefineProperty(repaired, key, descriptor);
    }
  }

  const keys = ObjectGetOwnPropertyNames(source);
  for (let i = 0; i < keys.length; i++) {
    const key = keys[i];
    const descriptor = ObjectGetOwnPropertyDescriptor(source, key)!;
    if (!hasValue(descriptor) ||
        typeof descriptor.value === 'function' ||
        typeof descriptor.value === 'symbol') {
      continue;
    }
    const existing = ObjectGetOwnPropertyDescriptor(repaired, key);
    const value: unknown = descriptor.value !== null &&
      typeof descriptor.value === 'object' ?
      repairClone(descriptor.value, existing?.value, seen) : descriptor.value;
    if ((existing !== undefined && existing.value === value) ||
        existing?.configurable === false) {
      continue;
    }
    redefine(repaired, key, descriptor, value);
  }
  return repaired;
}

/** Defines `key` as `descriptor` has it, with another value. */
function redefine(target: object, key: string, descriptor: PropertyDescriptor, value: unknown): void {
  ObjectDefineProperty(target, key, {
    __proto__: null,
    configurable: descriptor.configurable,
    enumerable: descriptor.enumerable,
    value,
    writable: descriptor.writable,
  } as PropertyDescriptor);
}

function repairClone(source: unknown, clone: unknown, seen: Seen): unknown {
  if (source === null || (typeof source !== 'object' &&
                          typeof source !== 'function')) {
    return clone === undefined ? source : clone;
  }
  if (typeof source === 'function') return clone;
  if (seen.has(source)) return seen.get(source);
  if (isError(source)) return repairError(source, clone, seen);
  let copy: object;
  if (clone === null || typeof clone !== 'object') {
    try {
      copy = structuredClone(source);
    } catch {
      const prototype = ObjectGetPrototypeOf(source) as object | null;
      if (!ArrayIsArray(source) && prototype !== null &&
          prototype !== ObjectPrototype) {
        return clone;
      }
      copy = ArrayIsArray(source) ? [] : { __proto__: prototype };
    }
  } else {
    copy = clone;
  }
  seen.set(source, copy);
  if (isMap(source) && isMap(copy)) {
    const sourceEntries: [unknown, unknown][] = ArrayFrom(MapPrototypeEntries(source));
    const cloneEntries: [unknown, unknown][] = ArrayFrom(MapPrototypeEntries(copy));
    const repairedEntries: [unknown, unknown][] = [];
    for (let i = 0; i < sourceEntries.length; i++) {
      ArrayPrototypePush(repairedEntries, [
        repairClone(sourceEntries[i][0], cloneEntries[i][0], seen),
        repairClone(sourceEntries[i][1], cloneEntries[i][1], seen),
      ]);
    }
    MapPrototypeClear(copy);
    for (let i = 0; i < repairedEntries.length; i++) {
      MapPrototypeSet(copy, repairedEntries[i][0], repairedEntries[i][1]);
    }
    return copy;
  }
  if (isSet(source) && isSet(copy)) {
    const sourceValues: unknown[] = ArrayFrom(SetPrototypeValues(source));
    const cloneValues: unknown[] = ArrayFrom(SetPrototypeValues(copy));
    const repairedValues: unknown[] = [];
    for (let i = 0; i < sourceValues.length; i++) {
      ArrayPrototypePush(
        repairedValues, repairClone(sourceValues[i], cloneValues[i], seen));
    }
    SetPrototypeClear(copy);
    for (let i = 0; i < repairedValues.length; i++) {
      SetPrototypeAdd(copy, repairedValues[i]);
    }
    return copy;
  }
  const prototype = ObjectGetPrototypeOf(source) as object | null;
  if (prototype === null) ObjectSetPrototypeOf(copy, null);
  if (prototype !== null && prototype !== ObjectPrototype &&
      !ArrayIsArray(source)) {
    return copy;
  }
  const keys = ObjectKeys(source);
  for (let i = 0; i < keys.length; i++) {
    const key = keys[i];
    const descriptor = ObjectGetOwnPropertyDescriptor(source, key)!;
    if (!hasValue(descriptor)) continue;
    const existing = ObjectGetOwnPropertyDescriptor(copy, key);
    const value = repairClone(descriptor.value, existing?.value, seen);
    if ((existing !== undefined && existing.value === value) ||
        existing?.configurable === false) {
      continue;
    }
    redefine(copy, key, descriptor, value);
  }
  if (ArrayIsArray(source)) {
    const descriptor = ObjectGetOwnPropertyDescriptor(source, 'length')!;
    ObjectSetPrototypeOf(descriptor, null);
    ObjectDefineProperty(copy, 'length', descriptor);
  }
  return copy;
}

function cloneRecordData<T extends RecordData>(data: T): T {
  let clone: T;
  try {
    clone = structuredClone(data);
  } catch (error) {
    if (data.error === undefined) throw error;
    clone = structuredClone({ __proto__: null, ...data, error: undefined });
    clone.error = deserializeError(serializeError(data.error));
  }
  try {
    return repairClone(data, clone, new SafeMap()) as T;
  } catch {
    return clone;
  }
}

class BenchmarksStream extends Readable {
  #blocked = false;
  #drainWaiters: PromiseWithResolvers<void>[] = [];
  #hasReader = false;

  constructor() {
    super({
      __proto__: null,
      objectMode: true,
    });
  }

  override _read(): void {
    if (this.#blocked) {
      this.#blocked = false;
      const waiters = this.#drainWaiters;
      this.#drainWaiters = [];
      for (let i = 0; i < waiters.length; i++) waiters[i].resolve();
    }
  }

  override read(size?: number): unknown {
    if (size !== 0) this.#hasReader = true;
    return super.read(size);
  }

  override _destroy(error: Error | null, callback: (error?: Error | null) => void): void {
    const failure = error ??
      new ERR_INVALID_STATE('benchmark stream is closed');
    const waiters = this.#drainWaiters;
    this.#drainWaiters = [];
    for (let i = 0; i < waiters.length; i++) waiters[i].reject(failure);
    callback(error);
  }

  waitForDrain(): Promise<void> {
    if (this.destroyed) {
      return PromiseReject(this.errored ??
        new ERR_INVALID_STATE('benchmark stream is closed'));
    }
    if (!this.#blocked) return PromiseResolve();
    const waiter = PromiseWithResolvers<void>();
    ArrayPrototypePush(this.#drainWaiters, waiter);
    return waiter.promise;
  }

  plan(data: RecordData): boolean {
    return this[kEmitMessage]('bench:plan', data);
  }

  start(data: RecordData): boolean {
    return this[kEmitMessage]('bench:start', data);
  }

  sample(data: RecordData): boolean {
    return this[kEmitMessage]('bench:sample', data);
  }

  complete(data: RecordData): boolean {
    return this[kEmitMessage]('bench:complete', data);
  }

  diagnostic(data: RecordData): boolean {
    return this[kEmitMessage]('bench:diagnostic', data);
  }

  summary(data: RecordData): boolean {
    return this[kEmitMessage]('bench:summary', data);
  }

  end(): boolean {
    return this.#tryPush(null);
  }

  [kEmitMessage](type: RecordType, data: RecordData): boolean {
    const recordData = cloneRecordData(data);
    const record = { __proto__: null, type, data: recordData } as BenchRecord;
    if (this.listenerCount(type) > 0) {
      this.emit(type, cloneRecordData(recordData));
    }
    return this.#tryPush(record);
  }

  #tryPush(record: BenchRecord | null): boolean {
    if (this.destroyed) return false;
    const canPush = this.push(record);
    if (record !== null && !canPush && this.#hasReader) {
      this.#blocked = true;
      return false;
    }
    return true;
  }
}

export {
  BenchmarksStream,
};
