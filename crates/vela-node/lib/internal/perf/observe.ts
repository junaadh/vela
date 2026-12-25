// Ported from Node.js v26.12.1, lib/internal/perf/observe.js (MIT: see crates/vela-node/LICENSE).
// The code is Node's; Vela's changes are types, ES module imports and exports in place of
// `require` and `module.exports`, and what a `Vela:` comment says.
// There are no start-up snapshots to track garbage collections again after.

import {
  constants,
  observerCounts,
  setupObservers,
  updateGarbageCollectionTracking,
} from 'vela:node/performance_binding';
import {
  isPerformanceEntry,
  createPerformanceNodeEntry,
  type InspectOptions,
  type PerformanceEntry,
} from 'node:internal/perf/performance_entry';
import { codes } from 'node:internal/errors';
import {
  validateFunction,
  validateObject,
  validateThisInternalField,
} from 'node:internal/validators';
import {
  customInspectSymbol as kInspect,
  lazyDOMException,
  kEmptyObject,
  kEnumerableProperty,
} from 'node:internal/util';
import { setImmediate } from 'node:timers';
import { inspect } from 'node:internal/util/inspect';
import { now } from 'node:internal/perf/utils';

const {
  ArrayFrom,
  ArrayIsArray,
  ArrayPrototypeFilter,
  ArrayPrototypeIncludes,
  ArrayPrototypePush,
  ArrayPrototypeSlice,
  ArrayPrototypeSort,
  Error,
  MathMax,
  MathMin,
  ObjectDefineProperties,
  ObjectFreeze,
  SafeArrayPrototypePushApply,
  SafeMap,
  SafeSet,
  Symbol,
  SymbolToStringTag,
} = primordials;

const {
  NODE_PERFORMANCE_ENTRY_TYPE_GC,
  NODE_PERFORMANCE_ENTRY_TYPE_HTTP2,
  NODE_PERFORMANCE_ENTRY_TYPE_HTTP,
  NODE_PERFORMANCE_ENTRY_TYPE_NET,
  NODE_PERFORMANCE_ENTRY_TYPE_DNS,
  NODE_PERFORMANCE_ENTRY_TYPE_QUIC,
} = constants;

const {
  ERR_ILLEGAL_CONSTRUCTOR,
  ERR_INVALID_ARG_TYPE,
  ERR_INVALID_ARG_VALUE,
  ERR_MISSING_ARGS,
} = codes;

/** What is measured, from `startPerf` to `stopPerf`. */
interface PerfContext {
  type: string;
  name: string;
  detail?: object;
  startTime?: number;
}

type PerformanceObserverCallback = (list: PerformanceObserverEntryList, observer: PerformanceObserver) => void;

interface PerformanceObserverOptions {
  entryTypes?: string[];
  type?: string;
  buffered?: boolean;
}

const kBuffer: unique symbol = Symbol('kBuffer') as typeof kBuffer;
const kDispatch: unique symbol = Symbol('kDispatch') as typeof kDispatch;
const kMaybeBuffer: unique symbol = Symbol('kMaybeBuffer') as typeof kMaybeBuffer;

const kTypeSingle = 0;
const kTypeMultiple = 1;

const kSupportedEntryTypes: readonly string[] = ObjectFreeze([
  'dns',
  'function',
  'gc',
  'http',
  'http2',
  'mark',
  'measure',
  'net',
  'quic',
  'resource',
]);

// Performance timeline entry Buffers
let markEntryBuffer: PerformanceEntry[] = [];
let measureEntryBuffer: PerformanceEntry[] = [];
let resourceTimingBuffer: PerformanceEntry[] = [];
let resourceTimingSecondaryBuffer: PerformanceEntry[] = [];
const kPerformanceEntryBufferWarnSize = 1e6;
// https://www.w3.org/TR/timing-entrytypes-registry/#registry
// Default buffer limit for resource timing entries.
let resourceTimingBufferSizeLimit = 250;
let dispatchBufferFull: (type: string) => void;
let resourceTimingBufferFullPending = false;

const kClearPerformanceEntryBuffers = ObjectFreeze({
  'mark': 'performance.clearMarks',
  'measure': 'performance.clearMeasures',
});
const kWarnedEntryTypes = new SafeMap<string, boolean>();

const kObservers = new SafeSet<PerformanceObserver>();
const kPending = new SafeSet<PerformanceObserver>();
let isPending = false;

function queuePending(): void {
  if (isPending) return;
  isPending = true;
  setImmediate(() => {
    isPending = false;
    const pendings = ArrayFrom(kPending.values());
    kPending.clear();
    for (const pending of pendings)
      pending[kDispatch]();
  });
}

function getObserverType(type: string): number | undefined {
  switch (type) {
    case 'gc': return NODE_PERFORMANCE_ENTRY_TYPE_GC;
    case 'http2': return NODE_PERFORMANCE_ENTRY_TYPE_HTTP2;
    case 'http': return NODE_PERFORMANCE_ENTRY_TYPE_HTTP;
    case 'net': return NODE_PERFORMANCE_ENTRY_TYPE_NET;
    case 'dns': return NODE_PERFORMANCE_ENTRY_TYPE_DNS;
    case 'quic': return NODE_PERFORMANCE_ENTRY_TYPE_QUIC;
  }
}

function maybeDecrementObserverCounts(entryTypes: Set<string>): void {
  for (const type of entryTypes) {
    const observerType = getObserverType(type);

    if (observerType !== undefined) {
      observerCounts[observerType]--;

      // Removes the GC callbacks once the last 'gc' observer is gone.
      if (observerType === NODE_PERFORMANCE_ENTRY_TYPE_GC) {
        updateGarbageCollectionTracking();
      }
    }
  }
}

function maybeIncrementObserverCount(type: string): void {
  const observerType = getObserverType(type);

  if (observerType !== undefined) {
    observerCounts[observerType]++;
    // Installs the GC callbacks if they are not installed yet. This is
    // idempotent, so it is called whenever the 'gc' observer count changes.
    if (observerType === NODE_PERFORMANCE_ENTRY_TYPE_GC) {
      updateGarbageCollectionTracking();
    }
  }
}

const kSkipThrow: unique symbol = Symbol('kSkipThrow') as typeof kSkipThrow;
const performanceObserverSorter = (first: PerformanceEntry, second: PerformanceEntry): number => {
  return first.startTime - second.startTime;
};

class PerformanceObserverEntryList {
  declare [kBuffer]: PerformanceEntry[];

  constructor(skipThrowSymbol: symbol | undefined = undefined, entries: PerformanceEntry[] = []) {
    if (skipThrowSymbol !== kSkipThrow) {
      throw new ERR_ILLEGAL_CONSTRUCTOR();
    }

    this[kBuffer] = ArrayPrototypeSort(entries, performanceObserverSorter);
  }

  getEntries(): PerformanceEntry[] {
    validateThisInternalField(this, kBuffer, 'PerformanceObserverEntryList');
    return ArrayPrototypeSlice(this[kBuffer]);
  }

  getEntriesByType(type: string): PerformanceEntry[] {
    validateThisInternalField(this, kBuffer, 'PerformanceObserverEntryList');
    if (arguments.length === 0) {
      throw new ERR_MISSING_ARGS('type');
    }
    type = `${type}`;
    return ArrayPrototypeFilter(
      this[kBuffer],
      (entry) => entry.entryType === type);
  }

  getEntriesByName(name: string, type: string | null | undefined = undefined): PerformanceEntry[] {
    validateThisInternalField(this, kBuffer, 'PerformanceObserverEntryList');
    if (arguments.length === 0) {
      throw new ERR_MISSING_ARGS('name');
    }
    name = `${name}`;
    if (type != null /** not nullish */) {
      return ArrayPrototypeFilter(
        this[kBuffer],
        (entry) => entry.name === name && entry.entryType === type);
    }
    return ArrayPrototypeFilter(
      this[kBuffer],
      (entry) => entry.name === name);
  }

  [kInspect](depth: number, options: InspectOptions): unknown {
    if (depth < 0) return this;

    const opts = {
      ...options,
      depth: options.depth == null ? null : options.depth - 1,
    };

    return `PerformanceObserverEntryList ${inspect(this[kBuffer], opts)}`;
  }
}
ObjectDefineProperties(PerformanceObserverEntryList.prototype, {
  getEntries: kEnumerableProperty,
  getEntriesByType: kEnumerableProperty,
  getEntriesByName: kEnumerableProperty,
  [SymbolToStringTag]: {
    __proto__: null,
    writable: false,
    enumerable: false,
    configurable: true,
    value: 'PerformanceObserverEntryList',
  },
});

class PerformanceObserver {
  #buffer: PerformanceEntry[] = [];
  #entryTypes = new SafeSet<string>();
  #type: typeof kTypeSingle | typeof kTypeMultiple | undefined;
  #callback: PerformanceObserverCallback;

  constructor(callback: PerformanceObserverCallback) {
    validateFunction(callback, 'callback');
    this.#callback = callback;
  }

  observe(options: PerformanceObserverOptions = kEmptyObject): void {
    validateObject(options, 'options');
    const {
      entryTypes,
      type,
      buffered,
    } = { ...options };
    if (entryTypes === undefined && type === undefined)
      throw new ERR_MISSING_ARGS('options.entryTypes', 'options.type');
    if (entryTypes != null && type != null)
      throw new ERR_INVALID_ARG_VALUE('options.entryTypes',
                                      entryTypes,
                                      'options.entryTypes can not set with ' +
                                      'options.type together');

    switch (this.#type) {
      case undefined:
        if (entryTypes !== undefined) this.#type = kTypeMultiple;
        if (type !== undefined) this.#type = kTypeSingle;
        break;
      case kTypeSingle:
        if (entryTypes !== undefined)
          throw lazyDOMException(
            'PerformanceObserver can not change to multiple observations',
            'InvalidModificationError');
        break;
      case kTypeMultiple:
        if (type !== undefined)
          throw lazyDOMException(
            'PerformanceObserver can not change to single observation',
            'InvalidModificationError');
        break;
    }

    if (this.#type === kTypeMultiple) {
      if (!ArrayIsArray(entryTypes)) {
        throw new ERR_INVALID_ARG_TYPE(
          'options.entryTypes',
          'string[]',
          entryTypes);
      }
      maybeDecrementObserverCounts(this.#entryTypes);
      this.#entryTypes.clear();
      for (let n = 0; n < entryTypes.length; n++) {
        const entryType = entryTypes[n];
        // Count each entry type at most once per observer, as disconnect()
        // decrements the counts once per observed type.
        if (ArrayPrototypeIncludes(kSupportedEntryTypes, entryType) &&
            !this.#entryTypes.has(entryType)) {
          this.#entryTypes.add(entryType);
          maybeIncrementObserverCount(entryType);
        }
      }
    } else {
      if (type === undefined || !ArrayPrototypeIncludes(kSupportedEntryTypes, type))
        return;
      // Observing the same type again only replaces the options.
      if (!this.#entryTypes.has(type)) {
        this.#entryTypes.add(type);
        maybeIncrementObserverCount(type);
      }
      if (buffered) {
        const entries = filterBufferMapByNameAndType(undefined, type);
        SafeArrayPrototypePushApply(this.#buffer, entries);
        kPending.add(this);
        if (kPending.size)
          queuePending();
      }
    }

    if (this.#entryTypes.size)
      kObservers.add(this);
    else
      this.disconnect();
  }

  disconnect(): void {
    maybeDecrementObserverCounts(this.#entryTypes);
    kObservers.delete(this);
    kPending.delete(this);
    this.#buffer = [];
    this.#entryTypes.clear();
    this.#type = undefined;
  }

  takeRecords(): PerformanceEntry[] {
    const list = this.#buffer;
    this.#buffer = [];
    return list;
  }

  static get supportedEntryTypes(): readonly string[] {
    return kSupportedEntryTypes;
  }

  [kMaybeBuffer](entry: PerformanceEntry): void {
    if (!this.#entryTypes.has(entry.entryType))
      return;
    ArrayPrototypePush(this.#buffer, entry);
    kPending.add(this);
    if (kPending.size)
      queuePending();
  }

  [kDispatch](): void {
    const entryList = new PerformanceObserverEntryList(kSkipThrow, this.takeRecords());

    this.#callback(entryList, this);
  }

  [kInspect](depth: number, options: InspectOptions): unknown {
    if (depth < 0) return this;

    const opts = {
      ...options,
      depth: options.depth == null ? null : options.depth - 1,
    };

    return `PerformanceObserver ${inspect({
      connected: kObservers.has(this),
      pending: kPending.has(this),
      entryTypes: ArrayFrom(this.#entryTypes),
      buffer: this.#buffer,
    }, opts)}`;
  }
}
ObjectDefineProperties(PerformanceObserver.prototype, {
  observe: kEnumerableProperty,
  disconnect: kEnumerableProperty,
  takeRecords: kEnumerableProperty,
  [SymbolToStringTag]: {
    __proto__: null,
    writable: false,
    enumerable: false,
    configurable: true,
    value: 'PerformanceObserver',
  },
});

/**
 * https://www.w3.org/TR/performance-timeline/#dfn-queue-a-performanceentry
 *
 * Add the performance entry to the interested performance observer's queue.
 */
function enqueue(entry: PerformanceEntry): void {
  if (!isPerformanceEntry(entry))
    throw new ERR_INVALID_ARG_TYPE('entry', 'PerformanceEntry', entry);

  for (const obs of kObservers) {
    obs[kMaybeBuffer](entry);
  }
}

/**
 * Add the user timing entry to the global buffer.
 */
function bufferUserTiming(entry: PerformanceEntry): void {
  const entryType = entry.entryType;
  let buffer: PerformanceEntry[];
  if (entryType === 'mark') {
    buffer = markEntryBuffer;
  } else if (entryType === 'measure') {
    buffer = measureEntryBuffer;
  } else {
    return;
  }

  ArrayPrototypePush(buffer, entry);
  const count = buffer.length;

  if (count > kPerformanceEntryBufferWarnSize &&
    !kWarnedEntryTypes.has(entryType)) {
    kWarnedEntryTypes.set(entryType, true);
    // No error code for this since it is a Warning
    // eslint-disable-next-line no-restricted-syntax
    const w = new Error('Possible perf_hooks memory leak detected. ' +
                        `${count} ${entryType} entries added to the global ` +
                        'performance entry buffer. Use ' +
                        `${kClearPerformanceEntryBuffers[entryType as keyof typeof kClearPerformanceEntryBuffers]} to ` +
                        'clear the buffer.') as Error & { entryType: string; count: number };
    w.name = 'MaxPerformanceEntryBufferExceededWarning';
    w.entryType = entryType;
    w.count = count;
    process.emitWarning(w);
  }
}

/**
 * Add the resource timing entry to the global buffer if the buffer size is not
 * exceeding the buffer limit, or dispatch a buffer full event on the global
 * performance object.
 *
 * See also https://www.w3.org/TR/resource-timing-2/#dfn-add-a-performanceresourcetiming-entry
 */
function bufferResourceTiming(entry: PerformanceEntry): void {
  if (resourceTimingBuffer.length < resourceTimingBufferSizeLimit && !resourceTimingBufferFullPending) {
    ArrayPrototypePush(resourceTimingBuffer, entry);
    return;
  }

  if (!resourceTimingBufferFullPending) {
    resourceTimingBufferFullPending = true;
    setImmediate(() => {
      while (resourceTimingSecondaryBuffer.length > 0) {
        const excessNumberBefore = resourceTimingSecondaryBuffer.length;
        dispatchBufferFull('resourcetimingbufferfull');

        // Calculate the number of items to be pushed to the global buffer.
        const numbersToPreserve = MathMax(
          MathMin(resourceTimingBufferSizeLimit - resourceTimingBuffer.length, resourceTimingSecondaryBuffer.length),
          0,
        );
        const excessNumberAfter = resourceTimingSecondaryBuffer.length - numbersToPreserve;
        for (let idx = 0; idx < numbersToPreserve; idx++) {
          ArrayPrototypePush(resourceTimingBuffer, resourceTimingSecondaryBuffer[idx]);
        }

        if (excessNumberBefore <= excessNumberAfter) {
          resourceTimingSecondaryBuffer = [];
        }
      }
      resourceTimingBufferFullPending = false;
    });
  }

  ArrayPrototypePush(resourceTimingSecondaryBuffer, entry);
}

// https://w3c.github.io/resource-timing/#dom-performance-setresourcetimingbuffersize
function setResourceTimingBufferSize(maxSize: number): void {
  // If the maxSize parameter is less than resource timing buffer current
  // size, no PerformanceResourceTiming objects are to be removed from the
  // performance entry buffer.
  resourceTimingBufferSizeLimit = maxSize;
}

function setDispatchBufferFull(fn: (type: string) => void): void {
  dispatchBufferFull = fn;
}

function clearEntriesFromBuffer(type: string, name?: string): void {
  if (type !== 'mark' && type !== 'measure' && type !== 'resource') {
    return;
  }

  if (type === 'mark') {
    markEntryBuffer = name === undefined ?
      [] : ArrayPrototypeFilter(markEntryBuffer, (entry) => entry.name !== name);
  } else if (type === 'measure') {
    measureEntryBuffer = name === undefined ?
      [] : ArrayPrototypeFilter(measureEntryBuffer, (entry) => entry.name !== name);
  } else {
    resourceTimingBuffer = name === undefined ?
      [] : ArrayPrototypeFilter(resourceTimingBuffer, (entry) => entry.name !== name);
  }
}

function filterBufferMapByNameAndType(name?: string, type?: string): PerformanceEntry[] {
  let bufferList: PerformanceEntry[];
  if (type === 'mark') {
    bufferList = markEntryBuffer;
  } else if (type === 'measure') {
    bufferList = measureEntryBuffer;
  } else if (type === 'resource') {
    bufferList = resourceTimingBuffer;
  } else if (type !== undefined) {
    // Unrecognized type;
    return [];
  } else {
    bufferList = [];
    SafeArrayPrototypePushApply(bufferList, markEntryBuffer);
    SafeArrayPrototypePushApply(bufferList, measureEntryBuffer);
    SafeArrayPrototypePushApply(bufferList, resourceTimingBuffer);
  }
  if (name !== undefined) {
    bufferList = ArrayPrototypeFilter(bufferList, (buffer) => buffer.name === name);
  } else if (type !== undefined) {
    bufferList = ArrayPrototypeSlice(bufferList);
  }

  return ArrayPrototypeSort(bufferList, performanceObserverSorter);
}

function observerCallback(name: string, type: string, startTime: number, duration: number, details?: object): void {
  const entry =
    createPerformanceNodeEntry(
      name,
      type,
      startTime,
      duration,
      details);

  enqueue(entry);
}

setupObservers(observerCallback);

function hasObserver(type: string): boolean {
  const observerType = getObserverType(type);
  return observerType !== undefined && observerCounts[observerType] > 0;
}


function startPerf<Key extends symbol>(target: { [K in Key]?: PerfContext }, key: Key, context: PerfContext): void {
  target[key] = {
    ...context,
    startTime: now(),
  };
}

function stopPerf<Key extends symbol>(
  target: { [K in Key]?: PerfContext },
  key: Key,
  context: { detail?: object } = kEmptyObject,
): void {
  const ctx = target[key];
  if (!ctx) {
    return;
  }
  const startTime = ctx.startTime ?? 0;
  const entry = createPerformanceNodeEntry(
    ctx.name,
    ctx.type,
    startTime,
    now() - startTime,
    { ...ctx.detail, ...context.detail },
  );
  enqueue(entry);
}

/** An entry whose times the one who made it took. */
function emitPerf(type: string, name: string, start: number, duration: number, detail: object): void {
  if (hasObserver(type)) enqueue(createPerformanceNodeEntry(name, type, start, duration, detail));
}

export {
  PerformanceObserver,
  PerformanceObserverEntryList,
  enqueue,
  emitPerf,
  hasObserver,
  clearEntriesFromBuffer,
  filterBufferMapByNameAndType,
  startPerf,
  stopPerf,

  bufferUserTiming,
  bufferResourceTiming,
  setResourceTimingBufferSize,
  setDispatchBufferFull,
};
export type { PerfContext };
