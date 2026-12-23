import { inspect } from 'node:util';
import {
  codes,
} from 'node:internal/errors';
import { customInspectSymbol, defineToStringTag, makeEnumerable } from 'node:internal/util';
import {
  EventTarget,
} from 'node:internal/event_target';
import { told } from 'node:internal/channel';
import { countObservers } from 'node:internal/perf/observe';
import { internalEventLoopUtilization, type EventLoopUtilization } from 'node:internal/perf/event_loop_utilization';
import { loopMetrics, loopTimes, uptime } from 'vela:node/process';
import { hrtimeBigInt } from 'node:internal/process/per_thread';
import {
  validateArray,
  validateBoolean,
  validateFunction,
  validateInt32,
  validateInteger,
  validateNumber,
  validateObject,
  validateString,
} from 'node:internal/validators';

const {
  ArrayFrom,
  ArrayIsArray,
  ArrayPrototypeFilter,
  ArrayPrototypeIncludes,
  ArrayPrototypePush,
  ArrayPrototypeSlice,
  ArrayPrototypeSort,
  BigInt,
  DateNow,
  MathFloor,
  MathMax,
  MathMin,
  MathSqrt,
  NumberIsFinite,
  NumberIsNaN,
  ObjectAssign,
  ObjectDefineProperties,
  ObjectDefineProperty,
  ObjectFreeze,
  ReflectApply,
  ReflectConstruct,
  SafeMap,
  SafeSet,
  SafeWeakSet,
  Symbol,
  SymbolToStringTag,
} = primordials;

const {
  ERR_INVALID_ARG_TYPE,
  ERR_INVALID_ARG_VALUE,
  ERR_MISSING_ARGS,
  ERR_PERFORMANCE_INVALID_TIMESTAMP,
  ERR_PERFORMANCE_MEASURE_INVALID_OPTIONS,
} = codes;

// Both count from the program's start, for a worker that of the program that made it.
// `hrtime` counts from this process's own start.
const ownOrigin: number = DateNow() - Number(hrtimeBigInt()) / 1e6;
const timeOrigin: number = told.__VELA_TIME_ORIGIN === undefined ? ownOrigin : Number(told.__VELA_TIME_ORIGIN);

function now(): number {
  return ownOrigin - timeOrigin + uptime() * 1000;
}

// ---------------------------------------------------------------------------
// Constants
// ---------------------------------------------------------------------------

const kEmptyOptions: PerformanceObserverOptions = ObjectFreeze({});

const constants = ObjectFreeze({
  NODE_PERFORMANCE_GC_MAJOR: 4,
  NODE_PERFORMANCE_GC_MINOR: 1,
  NODE_PERFORMANCE_GC_INCREMENTAL: 8,
  NODE_PERFORMANCE_GC_WEAKCB: 16,
  NODE_PERFORMANCE_GC_FLAGS_NO: 0,
  NODE_PERFORMANCE_GC_FLAGS_CONSTRUCT_RETAINED: 2,
  NODE_PERFORMANCE_GC_FLAGS_FORCED: 4,
  NODE_PERFORMANCE_GC_FLAGS_SYNCHRONOUS_PHANTOM_PROCESSING: 8,
  NODE_PERFORMANCE_GC_FLAGS_ALL_AVAILABLE_GARBAGE: 16,
  NODE_PERFORMANCE_GC_FLAGS_ALL_EXTERNAL_MEMORY: 32,
  NODE_PERFORMANCE_GC_FLAGS_SCHEDULE_IDLE: 64,
  NODE_PERFORMANCE_MILESTONE_TIME_ORIGIN_TIMESTAMP: 0,
  NODE_PERFORMANCE_MILESTONE_TIME_ORIGIN: 1,
  NODE_PERFORMANCE_MILESTONE_ENVIRONMENT: 2,
  NODE_PERFORMANCE_MILESTONE_NODE_START: 3,
  NODE_PERFORMANCE_MILESTONE_V8_START: 4,
  NODE_PERFORMANCE_MILESTONE_LOOP_START: 5,
  NODE_PERFORMANCE_MILESTONE_LOOP_EXIT: 6,
  NODE_PERFORMANCE_MILESTONE_BOOTSTRAP_COMPLETE: 7,
});

// ---------------------------------------------------------------------------
// PerformanceEntry hierarchy
// ---------------------------------------------------------------------------

// `Name { ... }` of what `shown` holds, as Node's performance objects show.
function inspectAs(value: object, shown: unknown, depth: number, options: InspectOptions): unknown {
  if (depth < 0) return value;
  const inner = { ...options, depth: options.depth == null ? null : options.depth - 1 };
  return `${value.constructor.name} ${inspect(shown, inner)}`;
}

interface InspectOptions {
  depth?: number | null;
}

class PerformanceEntry {
  #name: string;
  #entryType: string;
  #startTime: number;
  #duration: number;

  constructor(name = '', entryType = '', startTime = 0, duration = 0) {
    this.#name = name;
    this.#entryType = entryType;
    this.#startTime = startTime;
    this.#duration = duration;
  }

  get name(): string {
    return this.#name;
  }

  get entryType(): string {
    return this.#entryType;
  }

  get startTime(): number {
    return this.#startTime;
  }

  get duration(): number {
    return this.#duration;
  }

  toJSON(): Record<string, unknown> {
    return {
      name: this.name,
      entryType: this.entryType,
      startTime: this.startTime,
      duration: this.duration,
    };
  }

  [customInspectSymbol](depth: number, options: InspectOptions): unknown {
    return inspectAs(this, this.toJSON(), depth, options);
  }
}

export interface PerformanceMarkOptions {
  detail?: unknown;
  startTime?: number;
}

class PerformanceMark extends PerformanceEntry {
  #detail: unknown;

  constructor(name: string, options: PerformanceMarkOptions | undefined = undefined) {
    if (arguments.length < 1) {
      throw new ERR_MISSING_ARGS('name');
    }
    const opts = options ?? {};
    if (options !== undefined && options !== null) {
      validateObject(options, 'options');
    }
    let startTime = now();
    if (opts.startTime !== undefined) {
      validateNumber(opts.startTime, 'options.startTime');
      if (opts.startTime < 0) {
        throw new ERR_PERFORMANCE_INVALID_TIMESTAMP(opts.startTime);
      }
      startTime = opts.startTime;
    }
    super(String(name), 'mark', startTime, 0);
    this.#detail = opts.detail !== undefined ? opts.detail : null;
  }

  get detail(): unknown {
    return this.#detail;
  }

  override toJSON(): Record<string, unknown> {
    return {
      name: this.name,
      entryType: this.entryType,
      startTime: this.startTime,
      duration: this.duration,
      detail: this.detail,
    };
  }
}

ObjectDefineProperty(PerformanceMark.prototype, SymbolToStringTag, {
  __proto__: null,
  configurable: true,
  value: 'PerformanceMark',
});

class PerformanceMeasure extends PerformanceEntry {
  #detail: unknown;

  constructor(name = '', startTime = 0, duration = 0, detail: unknown = null) {
    super(name, 'measure', startTime, duration);
    this.#detail = detail;
  }

  get detail(): unknown {
    return this.#detail;
  }

  override toJSON(): Record<string, unknown> {
    return {
      name: this.name,
      entryType: this.entryType,
      startTime: this.startTime,
      duration: this.duration,
      detail: this.detail,
    };
  }
}

ObjectDefineProperty(PerformanceMeasure.prototype, SymbolToStringTag, {
  __proto__: null,
  configurable: true,
  value: 'PerformanceMeasure',
});

// What a fetch tells of one request.
interface TimingInfo {
  startTime?: number;
  endTime?: number;
  finalServiceWorkerStartTime?: number;
  redirectStartTime?: number;
  redirectEndTime?: number;
  postRedirectStartTime?: number;
  finalNetworkRequestStartTime?: number;
  finalResponseHeadersStartTime?: number;
  firstInterimNetworkResponseStartTime?: number;
  finalNetworkResponseStartTime?: number;
  encodedBodySize?: number;
  decodedBodySize?: number;
  finalConnectionTimingInfo?: {
    domainLookupStartTime?: number;
    domainLookupEndTime?: number;
    connectionStartTime?: number;
    connectionEndTime?: number;
    secureConnectionStartTime?: number;
    ALPNNegotiatedProtocol?: string;
  };
}

interface BodyInfo {
  renderBlockingStatus?: string;
  contentType?: string;
  contentEncoding?: string;
}

class PerformanceResourceTiming extends PerformanceEntry {
  #timing: TimingInfo;
  #initiatorType: string;
  #cacheMode: string;
  #body: BodyInfo;
  #responseStatus: number;
  #deliveryType: string;

  constructor(name = '', timing: TimingInfo = {}, initiatorType = '', cacheMode = '',
              body: BodyInfo = {}, responseStatus = 0, deliveryType = '') {
    super(name, 'resource', timing.startTime ?? 0, (timing.endTime ?? 0) - (timing.startTime ?? 0));
    this.#timing = timing;
    this.#initiatorType = initiatorType;
    this.#cacheMode = cacheMode;
    this.#body = body;
    this.#responseStatus = responseStatus;
    this.#deliveryType = deliveryType;
  }

  // As Node has them: its own, and not enumerable.
  override get name(): string {
    return super.name;
  }

  override get startTime(): number {
    return super.startTime;
  }

  override get duration(): number {
    return super.duration;
  }

  get initiatorType(): string {
    return this.#initiatorType;
  }

  get workerStart(): number | undefined {
    return this.#timing.finalServiceWorkerStartTime;
  }

  get redirectStart(): number | undefined {
    return this.#timing.redirectStartTime;
  }

  get redirectEnd(): number | undefined {
    return this.#timing.redirectEndTime;
  }

  get fetchStart(): number | undefined {
    return this.#timing.postRedirectStartTime;
  }

  get domainLookupStart(): number | undefined {
    return this.#timing.finalConnectionTimingInfo?.domainLookupStartTime;
  }

  get domainLookupEnd(): number | undefined {
    return this.#timing.finalConnectionTimingInfo?.domainLookupEndTime;
  }

  get connectStart(): number | undefined {
    return this.#timing.finalConnectionTimingInfo?.connectionStartTime;
  }

  get connectEnd(): number | undefined {
    return this.#timing.finalConnectionTimingInfo?.connectionEndTime;
  }

  get secureConnectionStart(): number | undefined {
    return this.#timing.finalConnectionTimingInfo?.secureConnectionStartTime;
  }

  get nextHopProtocol(): string | undefined {
    return this.#timing.finalConnectionTimingInfo?.ALPNNegotiatedProtocol;
  }

  get requestStart(): number | undefined {
    return this.#timing.finalNetworkRequestStartTime;
  }

  get finalResponseHeadersStart(): number | undefined {
    return this.#timing.finalResponseHeadersStartTime;
  }

  get firstInterimResponseStart(): number | undefined {
    return this.#timing.firstInterimNetworkResponseStartTime ?? 0;
  }

  get responseStart(): number | undefined {
    return this.#timing.finalNetworkResponseStartTime;
  }

  get responseEnd(): number | undefined {
    return this.#timing.endTime;
  }

  get encodedBodySize(): number | undefined {
    return this.#timing.encodedBodySize;
  }

  get decodedBodySize(): number | undefined {
    return this.#timing.decodedBodySize;
  }

  get transferSize(): number {
    return this.#cacheMode === 'local' ? 0 : this.#cacheMode === 'validated' ? 300 : (this.#timing.encodedBodySize ?? 0) + 300;
  }

  get deliveryType(): string {
    return this.#deliveryType;
  }

  get responseStatus(): number {
    return this.#responseStatus;
  }

  get renderBlockingStatus(): string {
    return this.#body.renderBlockingStatus || 'non-blocking';
  }

  get contentType(): string {
    return this.#body.contentType ?? '';
  }

  get contentEncoding(): string {
    return this.#body.contentEncoding ?? '';
  }

  override toJSON(): Record<string, unknown> {
    return {
      name: this.name,
      entryType: this.entryType,
      startTime: this.startTime,
      duration: this.duration,
      initiatorType: this.initiatorType,
      nextHopProtocol: this.nextHopProtocol,
      workerStart: this.workerStart,
      redirectStart: this.redirectStart,
      redirectEnd: this.redirectEnd,
      fetchStart: this.fetchStart,
      domainLookupStart: this.domainLookupStart,
      domainLookupEnd: this.domainLookupEnd,
      connectStart: this.connectStart,
      connectEnd: this.connectEnd,
      secureConnectionStart: this.secureConnectionStart,
      requestStart: this.requestStart,
      finalResponseHeadersStart: this.finalResponseHeadersStart,
      firstInterimResponseStart: this.firstInterimResponseStart,
      responseStart: this.responseStart,
      responseEnd: this.responseEnd,
      transferSize: this.transferSize,
      encodedBodySize: this.encodedBodySize,
      decodedBodySize: this.decodedBodySize,
      deliveryType: this.deliveryType,
      responseStatus: this.responseStatus,
      renderBlockingStatus: this.renderBlockingStatus,
      contentType: this.contentType,
      contentEncoding: this.contentEncoding,
    };
  }
}

ObjectDefineProperty(PerformanceResourceTiming.prototype, SymbolToStringTag, {
  __proto__: null,
  configurable: true,
  value: 'PerformanceResourceTiming',
});

// A time the host counts from this process's start, as `now` counts; -1 is "not yet".
function milestone(time: number): number {
  return time < 0 ? -1 : ownOrigin - timeOrigin + time;
}

class PerformanceNodeTiming extends PerformanceEntry {
  readonly nodeStart = 0;
  readonly v8Start = 0;
  readonly bootstrapComplete = 0;
  readonly environment = 0;
  declare readonly loopStart: number;
  declare readonly loopExit: number;
  declare readonly idleTime: number;

  get uvMetricsInfo(): { loopCount: number; events: number; eventsWaiting: number } {
    const { 0: loopCount, 1: events, 2: eventsWaiting } = loopMetrics();
    return { loopCount, events, eventsWaiting };
  }

  get uvMetricsInfoBigInt(): { loopCount: bigint; events: bigint; eventsWaiting: bigint } {
    const { 0: loopCount, 1: events, 2: eventsWaiting } = loopMetrics();
    return { loopCount: BigInt(loopCount), events: BigInt(events), eventsWaiting: BigInt(eventsWaiting) };
  }

  constructor() {
    super('node', 'node', 0, 0);
    ObjectDefineProperty(this, 'loopStart', {
      __proto__: null,
      enumerable: true,
      configurable: true,
      get: () => milestone(loopTimes()[0]),
    });
    ObjectDefineProperty(this, 'loopExit', {
      __proto__: null,
      enumerable: true,
      configurable: true,
      get: () => milestone(loopTimes()[1]),
    });
    ObjectDefineProperty(this, 'idleTime', {
      __proto__: null,
      enumerable: true,
      configurable: true,
      get: () => loopTimes()[2],
    });
  }

  override get duration(): number {
    return now();
  }

  override toJSON(): Record<string, unknown> {
    return {
      name: this.name,
      entryType: this.entryType,
      startTime: this.startTime,
      duration: this.duration,
      nodeStart: this.nodeStart,
      v8Start: this.v8Start,
      bootstrapComplete: this.bootstrapComplete,
      environment: this.environment,
      loopStart: this.loopStart,
      loopExit: this.loopExit,
      idleTime: this.idleTime,
    };
  }
}

// ---------------------------------------------------------------------------
// Global timeline buffer & PerformanceObserver
// ---------------------------------------------------------------------------

const kMaybeBuffer: unique symbol = Symbol('kMaybeBuffer') as typeof kMaybeBuffer;
const kDispatch: unique symbol = Symbol('kDispatch') as typeof kDispatch;

const SUPPORTED_ENTRY_TYPES = ObjectFreeze([
  'dns',
  'function',
  'gc',
  'http',
  'http2',
  'mark',
  'measure',
  'net',
  'node',
  'resource',
]);

let entryBuffer: PerformanceEntry[] = [];
const markTimestamps: Map<string, number> = new SafeMap();
const activeObservers: Set<PerformanceObserver> = new SafeSet();
let resourceTimingBufferSize = 250;

function enqueueEntry(entry: PerformanceEntry, storeInBuffer = true): void {
  if (storeInBuffer) {
    ArrayPrototypePush(entryBuffer, entry);
  }
  activeObservers.forEach((obs) => {
    obs[kMaybeBuffer](entry);
  });
}

/** An entry of something Node measures itself, such as a connection: `PerformanceNodeEntry`. */
class PerformanceNodeEntry extends PerformanceEntry {
  #detail: unknown;

  constructor(name: string, type: string, start: number, duration: number, detail: unknown) {
    super(name, type, start, duration);
    this.#detail = detail;
  }

  get detail(): unknown {
    return this.#detail;
  }

  override toJSON(): Record<string, unknown> {
    return { ...super.toJSON(), detail: this.#detail };
  }
}

function enqueueNodeEntry(name: string, type: string, start: number, duration: number, detail: object): void {
  enqueueEntry(new PerformanceNodeEntry(name, type, start, duration, detail), false);
}

class PerformanceObserverEntryList {
  #entries: PerformanceEntry[];

  constructor(entries: PerformanceEntry[] = []) {
    this.#entries = entries;
  }

  [customInspectSymbol](depth: number, options: InspectOptions): unknown {
    return inspectAs(this, this.#entries, depth, options);
  }

  getEntries(): PerformanceEntry[] {
    return ArrayPrototypeSlice(this.#entries);
  }

  getEntriesByName(name: string, type: string | undefined = undefined): PerformanceEntry[] {
    const n = String(name);
    const t = type !== undefined ? String(type) : undefined;
    return ArrayPrototypeFilter(
      this.#entries,
      (e) => e.name === n && (t === undefined || e.entryType === t),
    );
  }

  getEntriesByType(type: string): PerformanceEntry[] {
    const t = String(type);
    return ArrayPrototypeFilter(this.#entries, (e) => e.entryType === t);
  }
}

export interface PerformanceObserverOptions {
  entryTypes?: string[];
  type?: string;
  buffered?: boolean;
}

type PerformanceObserverCallback = (
  list: PerformanceObserverEntryList,
  observer: PerformanceObserver,
) => void;

class PerformanceObserver {
  static get supportedEntryTypes(): readonly string[] {
    return SUPPORTED_ENTRY_TYPES;
  }

  #callback: PerformanceObserverCallback;
  #entryTypes: Set<string> = new SafeSet();
  #buffer: PerformanceEntry[] = [];
  #scheduled = false;

  /** Tells what measures such entries that it observes them, or no longer does. */
  #count(by: number): void {
    this.#entryTypes.forEach((type) => countObservers(type, by, enqueueNodeEntry));
  }

  constructor(callback: PerformanceObserverCallback) {
    validateFunction(callback, 'callback');
    this.#callback = callback;
  }

  observe(options: PerformanceObserverOptions = kEmptyOptions): void {
    validateObject(options, 'options');
    const hasEntryTypes = options.entryTypes !== undefined;
    const hasType = options.type !== undefined;
    if (hasEntryTypes && hasType) {
      throw new ERR_INVALID_ARG_VALUE('options', options, 'cannot specify both entryTypes and type');
    }
    if (!hasEntryTypes && !hasType) {
      throw new ERR_INVALID_ARG_VALUE('options', options, 'must specify either entryTypes or type');
    }
    if (activeObservers.has(this)) this.#count(-1);
    if (hasEntryTypes) {
      validateArray(options.entryTypes, 'options.entryTypes');
      this.#entryTypes.clear();
      for (let i = 0; i < options.entryTypes!.length; i++) {
        const t = String(options.entryTypes![i]);
        if (ArrayPrototypeIncludes(SUPPORTED_ENTRY_TYPES, t)) {
          this.#entryTypes.add(t);
        }
      }
    } else if (hasType) {
      validateString(options.type, 'options.type');
      const t = options.type!;
      if (ArrayPrototypeIncludes(SUPPORTED_ENTRY_TYPES, t)) {
        this.#entryTypes.add(t);
      }
      if (options.buffered) {
        for (let i = 0; i < entryBuffer.length; i++) {
          if (entryBuffer[i].entryType === t) {
            this[kMaybeBuffer](entryBuffer[i]);
          }
        }
      }
    }
    if (this.#entryTypes.size > 0) {
      activeObservers.add(this);
      this.#count(1);
    }
  }

  disconnect(): void {
    if (activeObservers.delete(this)) this.#count(-1);
    this.#entryTypes.clear();
    this.#buffer = [];
    this.#scheduled = false;
  }

  takeRecords(): PerformanceEntry[] {
    const out = this.#buffer;
    this.#buffer = [];
    return out;
  }

  [kMaybeBuffer](entry: PerformanceEntry): void {
    if (!this.#entryTypes.has(entry.entryType)) return;
    ArrayPrototypePush(this.#buffer, entry);
    if (!this.#scheduled) {
      this.#scheduled = true;
      queueMicrotask(() => this[kDispatch]());
    }
  }

  [kDispatch](): void {
    this.#scheduled = false;
    if (this.#buffer.length === 0) return;
    const list = new PerformanceObserverEntryList(this.takeRecords());
    this.#callback(list, this);
  }

  [customInspectSymbol](depth: number, options: InspectOptions): unknown {
    return inspectAs(this, {
      connected: activeObservers.has(this),
      pending: this.#scheduled,
      entryTypes: ArrayFrom(this.#entryTypes),
      buffer: this.#buffer,
    }, depth, options);
  }
}

// ---------------------------------------------------------------------------
// Histogram & monitorEventLoopDelay
// ---------------------------------------------------------------------------

export interface HistogramOptions {
  lowest?: number | bigint;
  highest?: number | bigint;
  figures?: number;
}

class RecordableHistogram {
  #lowest: number;
  #highest: number;
  #samples: number[] = [];
  #sum = 0;
  #sumSq = 0;
  #min = Number.MAX_SAFE_INTEGER;
  #max = 0;
  #exceeds = 0;
  #lastDelta: bigint | null = null;

  constructor(options?: HistogramOptions) {
    const opts = options ?? {};
    const lowest = opts.lowest !== undefined ? Number(opts.lowest) : 1;
    const highest = opts.highest !== undefined ? Number(opts.highest) : Number.MAX_SAFE_INTEGER;
    const figures = opts.figures !== undefined ? opts.figures : 3;
    if (!NumberIsFinite(lowest) || lowest < 1) {
      throw new ERR_INVALID_ARG_VALUE('options.lowest', opts.lowest);
    }
    if (!NumberIsFinite(highest) || highest < 2 * lowest) {
      throw new ERR_INVALID_ARG_VALUE('options.highest', opts.highest);
    }
    validateInteger(figures, 'options.figures', 1, 5);
    this.#lowest = lowest;
    this.#highest = highest;
  }

  get count(): number {
    return this.#samples.length;
  }

  get countBigInt(): bigint {
    return BigInt(this.#samples.length);
  }

  get min(): number {
    return this.#samples.length === 0 ? 9223372036854776000 : this.#min;
  }

  get minBigInt(): bigint {
    return this.#samples.length === 0 ? 9223372036854775807n : BigInt(MathFloor(this.#min));
  }

  get max(): number {
    return this.#max;
  }

  get maxBigInt(): bigint {
    return BigInt(MathFloor(this.#max));
  }

  get mean(): number {
    return this.#samples.length === 0 ? Number.NaN : this.#sum / this.#samples.length;
  }

  get stddev(): number {
    if (this.#samples.length === 0) return Number.NaN;
    const mean = this.#sum / this.#samples.length;
    const variance = MathMax(0, this.#sumSq / this.#samples.length - mean * mean);
    return MathSqrt(variance);
  }

  get exceeds(): number {
    return this.#exceeds;
  }

  get exceedsBigInt(): bigint {
    return BigInt(this.#exceeds);
  }

  get percentiles(): Map<number, number> {
    const map = new SafeMap<number, number>();
    if (this.#samples.length === 0) return map;
    const sorted = ArrayPrototypeSort(ArrayPrototypeSlice(this.#samples), (a, b) => a - b);
    const n = sorted.length;
    for (let i = 0; i < n; i++) {
      const p = ((i + 1) / n) * 100;
      map.set(p, sorted[i]);
    }
    return map;
  }

  get percentilesBigInt(): Map<number, bigint> {
    const map = new SafeMap<number, bigint>();
    this.percentiles.forEach((v, k) => {
      map.set(k, BigInt(MathFloor(v)));
    });
    return map;
  }

  percentile(p: number): number {
    validateNumber(p, 'percentile', 0, 100);
    if (NumberIsNaN(p) || p <= 0 || p > 100) {
      throw new ERR_INVALID_ARG_VALUE('percentile', p);
    }
    if (this.#samples.length === 0) return 0;
    const sorted = ArrayPrototypeSort(ArrayPrototypeSlice(this.#samples), (a, b) => a - b);
    const idx = MathMin(sorted.length - 1, MathMax(0, MathFloor((p / 100) * sorted.length) - (p === 100 ? 1 : 0)));
    return sorted[idx];
  }

  percentileBigInt(p: number): bigint {
    return BigInt(MathFloor(this.percentile(p)));
  }

  record(val: number | bigint): void {
    const n = typeof val === 'bigint' ? Number(val) : val;
    if (typeof val !== 'number' && typeof val !== 'bigint') {
      throw new ERR_INVALID_ARG_TYPE('val', ['number', 'bigint'], val);
    }
    if (!NumberIsFinite(n) || n < 0) {
      throw new ERR_INVALID_ARG_VALUE('val', val);
    }
    if (n > this.#highest) {
      this.#exceeds++;
      return;
    }
    const clamped = MathMax(n, this.#lowest);
    ArrayPrototypePush(this.#samples, clamped);
    this.#sum += clamped;
    this.#sumSq += clamped * clamped;
    if (clamped < this.#min) this.#min = clamped;
    if (clamped > this.#max) this.#max = clamped;
  }

  recordDelta(): void {
    const current = hrtimeBigInt();
    if (this.#lastDelta !== null) {
      const delta = current - this.#lastDelta;
      if (delta > 0n) {
        this.record(delta);
      }
    }
    this.#lastDelta = current;
  }

  reset(): void {
    this.#samples = [];
    this.#sum = 0;
    this.#sumSq = 0;
    this.#min = Number.MAX_SAFE_INTEGER;
    this.#max = 0;
    this.#exceeds = 0;
    this.#lastDelta = null;
  }

  add(other: RecordableHistogram): void {
    if (!(other instanceof RecordableHistogram)) {
      throw new ERR_INVALID_ARG_TYPE('other', 'Histogram', other);
    }
    for (let i = 0; i < other.#samples.length; i++) {
      this.record(other.#samples[i]);
    }
    this.#exceeds += other.#exceeds;
  }
}

class IntervalHistogram extends RecordableHistogram {
  #resolution: number;
  #timer: ReturnType<typeof setInterval> | null = null;
  #lastTick: bigint = 0n;

  constructor(resolution = 10) {
    super({ lowest: 1, highest: 3_600_000_000_000, figures: 3 });
    this.#resolution = resolution;
  }

  enable(): boolean {
    if (this.#timer !== null) return false;
    this.#lastTick = hrtimeBigInt();
    this.#timer = setInterval(() => {
      const current = hrtimeBigInt();
      const expected = BigInt(this.#resolution) * 1_000_000n;
      const diff = current - this.#lastTick;
      this.#lastTick = current;
      const delay = diff > expected ? diff - expected : 1n;
      this.record(delay);
    }, this.#resolution);
    if (typeof (this.#timer as { unref?: () => void }).unref === 'function') {
      (this.#timer as { unref: () => void }).unref();
    }
    return true;
  }

  disable(): boolean {
    if (this.#timer === null) return false;
    clearInterval(this.#timer);
    this.#timer = null;
    return true;
  }
}

function createHistogram(options?: HistogramOptions): RecordableHistogram {
  if (options !== undefined) {
    validateObject(options, 'options');
  }
  return new RecordableHistogram(options);
}

function createSlidingWindowHistogram(options?: HistogramOptions & { size?: number }): RecordableHistogram {
  if (options !== undefined) {
    validateObject(options, 'options');
  }
  return new RecordableHistogram(options);
}

function monitorEventLoopDelay(options?: { resolution?: number }): IntervalHistogram {
  const opts = options ?? {};
  if (options !== undefined) {
    validateObject(options, 'options');
  }
  const resolution = opts.resolution ?? 10;
  validateInt32(resolution, 'options.resolution', 1);
  return new IntervalHistogram(resolution);
}

// ---------------------------------------------------------------------------
// eventLoopUtilization & timerify
// ---------------------------------------------------------------------------

export type { EventLoopUtilization };

function eventLoopUtilization(
  util1?: EventLoopUtilization,
  util2?: EventLoopUtilization,
): EventLoopUtilization {
  const { 0: start, 2: loopIdleTime } = loopTimes();
  return internalEventLoopUtilization(start < 0 ? -1 : now() - milestone(start), loopIdleTime, util1, util2);
}

export interface TimerifyOptions {
  histogram?: RecordableHistogram;
}

const timerifiedFns = new SafeWeakSet<(...args: never[]) => unknown>();

function timerify(
  fn: (...args: never[]) => unknown,
  options: TimerifyOptions | undefined = undefined,
): (...args: never[]) => unknown {
  validateFunction(fn, 'fn');
  if (options !== undefined) {
    validateObject(options, 'options');
    if (options.histogram !== undefined && !(options.histogram instanceof RecordableHistogram)) {
      throw new ERR_INVALID_ARG_TYPE('options.histogram', 'RecordableHistogram', options.histogram);
    }
  }
  const histogram = options?.histogram;
  const wrapped = function (this: unknown, ...args: unknown[]): unknown {
    const start = now();
    const startNs = histogram ? hrtimeBigInt() : 0n;
    const record = (): void => {
      const duration = now() - start;
      if (histogram) {
        const delta = hrtimeBigInt() - startNs;
        histogram.record(delta > 0n ? delta : 1n);
      }
      const entry = ObjectAssign(
        new PerformanceEntry(fn.name || 'anonymous', 'function', start, duration),
        { detail: args },
      );
      enqueueEntry(entry, false);
    };
    const isConstruct = new.target !== undefined;
    try {
      const result = isConstruct
        ? ReflectConstruct(fn, args, new.target === wrapped ? fn : new.target)
        : ReflectApply(fn, this, args);
      if (
        !isConstruct &&
        result !== null &&
        (typeof result === 'object' || typeof result === 'function') &&
        typeof (result as PromiseLike<unknown>).then === 'function'
      ) {
        return (result as Promise<unknown>).then(
          (val) => {
            record();
            return val;
          },
          (err) => {
            record();
            throw err;
          },
        );
      }
      record();
      return result;
    } catch (err) {
      record();
      throw err;
    }
  };
  ObjectDefineProperty(wrapped, 'name', {
    __proto__: null,
    configurable: true,
    value: `timerified ${fn.name}`,
  });
  ObjectDefineProperty(wrapped, 'length', {
    __proto__: null,
    configurable: true,
    value: fn.length,
  });
  timerifiedFns.add(wrapped);
  return wrapped;
}

// ---------------------------------------------------------------------------
// Performance class & singleton
// ---------------------------------------------------------------------------

export interface PerformanceMeasureOptions {
  start?: string | number;
  end?: string | number;
  duration?: number;
  detail?: unknown;
}

function resolveTimestamp(ts: string | number): number {
  if (typeof ts === 'number') {
    if (ts < 0) {
      throw new ERR_PERFORMANCE_INVALID_TIMESTAMP(ts);
    }
    return ts;
  }
  const str = String(ts);
  if (markTimestamps.has(str)) {
    return markTimestamps.get(str)!;
  }
  throw new ERR_INVALID_ARG_VALUE('mark', ts, `The "${str}" performance mark has not been set`);
}

function markResourceTiming(
  timingInfo: TimingInfo, requestedUrl: string, initiatorType: string, global: unknown,
  cacheMode: string, bodyInfo: BodyInfo, responseStatus: number, deliveryType = '',
): PerformanceResourceTiming {
  const entry = new PerformanceResourceTiming(
    requestedUrl, timingInfo, initiatorType, cacheMode, bodyInfo, responseStatus, deliveryType,
  );
  enqueueEntry(entry, true);
  return entry;
}

const nodeTiming = new PerformanceNodeTiming();
let onBufferFull: unknown = null;

class Performance extends EventTarget {
  constructor() {
    super();
  }

  get timeOrigin(): number {
    return timeOrigin;
  }

  get onresourcetimingbufferfull(): unknown {
    return onBufferFull;
  }

  set onresourcetimingbufferfull(listener: unknown) {
    onBufferFull = typeof listener === 'function' ? listener : null;
  }

  now(): number {
    return now();
  }

  mark(name: string, options: PerformanceMarkOptions | undefined = undefined): PerformanceMark {
    if (arguments.length < 1) {
      throw new ERR_MISSING_ARGS('name');
    }
    const mark = new PerformanceMark(name, options);
    markTimestamps.set(mark.name, mark.startTime);
    enqueueEntry(mark, true);
    return mark;
  }

  measure(
    name: string,
    startOrMeasureOptions: string | PerformanceMeasureOptions | undefined = undefined,
    endMark: string | undefined = undefined,
  ): PerformanceMeasure {
    if (arguments.length < 1) {
      throw new ERR_MISSING_ARGS('name');
    }
    let startTime = 0;
    let endTime = now();
    let detail: unknown = null;

    if (startOrMeasureOptions !== undefined && typeof startOrMeasureOptions === 'object' && startOrMeasureOptions !== null) {
      if (endMark !== undefined) {
        throw new ERR_PERFORMANCE_MEASURE_INVALID_OPTIONS('endMark must not be specified when startOrMeasureOptions is an object');
      }
      const opts = startOrMeasureOptions;
      if (opts.start === undefined && opts.end === undefined && opts.duration !== undefined) {
        throw new ERR_PERFORMANCE_MEASURE_INVALID_OPTIONS('One of options.start or options.end is required');
      }
      if (opts.start !== undefined && opts.end !== undefined && opts.duration !== undefined) {
        throw new ERR_PERFORMANCE_MEASURE_INVALID_OPTIONS('Must not have options.start, options.end, and options.duration specified');
      }
      detail = opts.detail !== undefined ? opts.detail : null;
      if (opts.start !== undefined) {
        startTime = resolveTimestamp(opts.start);
        if (opts.end !== undefined) {
          endTime = resolveTimestamp(opts.end);
        } else if (opts.duration !== undefined) {
          validateNumber(opts.duration, 'options.duration');
          endTime = startTime + opts.duration;
        }
      } else if (opts.end !== undefined) {
        endTime = resolveTimestamp(opts.end);
        if (opts.duration !== undefined) {
          validateNumber(opts.duration, 'options.duration');
          startTime = endTime - opts.duration;
        }
      }
    } else {
      if (startOrMeasureOptions !== undefined) {
        startTime = resolveTimestamp(startOrMeasureOptions);
      }
      if (endMark !== undefined) {
        endTime = resolveTimestamp(endMark);
      }
    }

    const measure = new PerformanceMeasure(String(name), startTime, endTime - startTime, detail);
    enqueueEntry(measure, true);
    return measure;
  }

  clearMarks(name: string | undefined = undefined): void {
    if (name === undefined) {
      markTimestamps.clear();
      entryBuffer = ArrayPrototypeFilter(entryBuffer, (e) => e.entryType !== 'mark');
    } else {
      const n = String(name);
      markTimestamps.delete(n);
      entryBuffer = ArrayPrototypeFilter(entryBuffer, (e) => !(e.entryType === 'mark' && e.name === n));
    }
  }

  clearMeasures(name: string | undefined = undefined): void {
    if (name === undefined) {
      entryBuffer = ArrayPrototypeFilter(entryBuffer, (e) => e.entryType !== 'measure');
    } else {
      const n = String(name);
      entryBuffer = ArrayPrototypeFilter(entryBuffer, (e) => !(e.entryType === 'measure' && e.name === n));
    }
  }

  clearResourceTimings(name: string | undefined = undefined): void {
    if (name === undefined) {
      entryBuffer = ArrayPrototypeFilter(entryBuffer, (e) => e.entryType !== 'resource');
    } else {
      const n = String(name);
      entryBuffer = ArrayPrototypeFilter(entryBuffer, (e) => !(e.entryType === 'resource' && e.name === n));
    }
  }

  setResourceTimingBufferSize(maxSize: number): void {
    resourceTimingBufferSize = Number(maxSize) >= 0 ? Number(maxSize) : 0;
    void resourceTimingBufferSize;
  }

  getEntries(): PerformanceEntry[] {
    return ArrayPrototypeSlice(entryBuffer);
  }

  getEntriesByName(name: string, type: string | undefined = undefined): PerformanceEntry[] {
    const n = String(name);
    const t = type !== undefined ? String(type) : undefined;
    return ArrayPrototypeFilter(
      entryBuffer,
      (e) => e.name === n && (t === undefined || e.entryType === t),
    );
  }

  getEntriesByType(type: string): PerformanceEntry[] {
    const t = String(type);
    return ArrayPrototypeFilter(entryBuffer, (e) => e.entryType === t);
  }

  toJSON(): Record<string, unknown> {
    return {
      nodeTiming: nodeTiming.toJSON(),
      timeOrigin,
      eventLoopUtilization: eventLoopUtilization(),
    };
  }

  [customInspectSymbol](depth: number, options: InspectOptions): unknown {
    return inspectAs(this, { nodeTiming, timeOrigin }, depth, options);
  }
}

// What Node adds to the class, not enumerable.
ObjectDefineProperties(Performance.prototype, {
  eventLoopUtilization: { __proto__: null, value: eventLoopUtilization, writable: true, configurable: true },
  nodeTiming: { __proto__: null, value: nodeTiming, writable: true, configurable: true },
  markResourceTiming: { __proto__: null, value: markResourceTiming, writable: true, configurable: true },
  timerify: { __proto__: null, value: timerify, writable: true, configurable: true },
});

ObjectDefineProperty(Performance.prototype, SymbolToStringTag, {
  __proto__: null,
  configurable: true,
  value: 'Performance',
});

makeEnumerable(Performance.prototype, [
  'clearMarks', 'clearMeasures', 'clearResourceTimings', 'getEntries', 'getEntriesByName',
  'getEntriesByType', 'mark', 'measure', 'now', 'setResourceTimingBufferSize', 'toJSON',
]);
makeEnumerable(Performance.prototype, ['onresourcetimingbufferfull', 'timeOrigin']);
makeEnumerable(PerformanceEntry.prototype, ['name', 'entryType', 'startTime', 'duration', 'toJSON']);
makeEnumerable(PerformanceMark.prototype, ['detail']);
makeEnumerable(PerformanceMeasure.prototype, ['detail']);
makeEnumerable(PerformanceResourceTiming.prototype, [
  'initiatorType',
  'nextHopProtocol',
  'workerStart',
  'redirectStart',
  'redirectEnd',
  'fetchStart',
  'domainLookupStart',
  'domainLookupEnd',
  'connectStart',
  'connectEnd',
  'secureConnectionStart',
  'requestStart',
  'finalResponseHeadersStart',
  'firstInterimResponseStart',
  'responseStart',
  'responseEnd',
  'transferSize',
  'encodedBodySize',
  'decodedBodySize',
  'deliveryType',
  'responseStatus',
  'renderBlockingStatus',
  'contentType',
  'contentEncoding',
]);
makeEnumerable(PerformanceObserver.prototype, ['disconnect', 'observe', 'takeRecords']);
makeEnumerable(PerformanceObserverEntryList.prototype, ['getEntries', 'getEntriesByName', 'getEntriesByType']);
makeEnumerable(PerformanceResourceTiming.prototype, ['toJSON']);
defineToStringTag(PerformanceObserver, 'PerformanceObserver');
defineToStringTag(PerformanceObserverEntryList, 'PerformanceObserverEntryList');

const performance = new Performance();

export {
  Performance,
  PerformanceEntry,
  PerformanceMark,
  PerformanceMeasure,
  PerformanceObserver,
  PerformanceObserverEntryList,
  PerformanceResourceTiming,
  monitorEventLoopDelay,
  eventLoopUtilization,
  timerify,
  createHistogram,
  createSlidingWindowHistogram,
  performance,
  constants,
};

export default {
  Performance,
  PerformanceEntry,
  PerformanceMark,
  PerformanceMeasure,
  PerformanceObserver,
  PerformanceObserverEntryList,
  PerformanceResourceTiming,
  monitorEventLoopDelay,
  eventLoopUtilization,
  timerify,
  createHistogram,
  createSlidingWindowHistogram,
  performance,
  constants,
};
