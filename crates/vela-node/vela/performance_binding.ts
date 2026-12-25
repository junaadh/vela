// Ported from Node.js v26.12.1, src/node_perf.cc and the JavaScript side of src/histogram.cc
// (MIT: see crates/vela-node/LICENSE): `internalBinding('performance')`. The histograms
// themselves are Rust's (src/histogram.rs); each object here has one attached.

import { nativeError } from 'vela:node/buffer_binding';
import * as native from 'vela:node/histogram';
import { start as startMonitor, stop as stopMonitor } from 'vela:node/loop_delay';
import { ignoreCollections, listenToCollections, tellCollections, type GarbageCollection } from 'vela:node/collections';
import { markBootstrapComplete } from 'vela:node/performance';
import { constants, loopIdleTime, milestones, now, timeOrigin } from 'vela:node/performance_time';
import { loopMetrics } from 'vela:node/process';

const {
  ArrayPrototypePush,
  BigInt,
  BigUint64Array,
  Error,
  Float64Array,
  MapPrototypeSet,
  Number,
  ObjectCreate,
  PromisePrototypeThen,
  RangeError,
  TypeError,
  Uint32Array,
} = primordials;

/** The numbers of what `measure` gives (`measure` in src/histogram.rs). */
const enum Measure {
  Count,
  Min,
  Max,
  Mean,
  Exceeds,
  Stddev,
  Skewness,
  Kurtosis,
  EwmaMean,
  EwmaStddev,
  EwmaErrorRate,
  ResetCount,
}

/** What `qrde` gives, with no prototype. */
interface QrdeResult {
  probabilities: Float64Array;
  quantiles: Float64Array;
  densities: Float64Array;
  count: bigint;
  bucketCount: number;
  corrections: number;
  dequantize: string;
}

const dequantizations = ['none', 'hdr', 'all'];

const invalidOptions = (): Error => nativeError(TypeError, 'ERR_INVALID_ARG_VALUE', 'Invalid histogram options');
const outOfRange = (name: string): Error => nativeError(RangeError, 'ERR_OUT_OF_RANGE', `${name} is out of range`);

/** What was made with `create`, or its error. */
function checkCreated(created: boolean | undefined): void {
  if (created === undefined) throw outOfRange('options');
  if (!created) throw invalidOptions();
}

/** Fills `map` from two columns. */
function fill<V>(map: Map<number, V>, keys: Float64Array | BigInt64Array, values: BigInt64Array, as: (value: bigint) => V): void {
  for (let i = 0; i < keys.length; i++) MapPrototypeSet(map, Number(keys[i]), as(values[i]));
}

const same = (value: bigint): bigint => value;

/** An object with no histogram yet, for one that a host function attaches. */
const bare = (): Histogram => ObjectCreate(Histogram.prototype) as Histogram;

class Histogram {
  constructor(lowest: number | bigint, highest: number | bigint, figures: number, halfLife = 0, threshold = 0) {
    checkCreated(native.create(this, lowest, highest, figures, halfLife, threshold));
  }

  static import(data: Uint8Array): Histogram {
    const histogram = bare();
    if (!native.importBytes(histogram, data)) {
      throw nativeError(TypeError, 'ERR_INVALID_ARG_VALUE', 'Invalid histogram export data');
    }
    return histogram;
  }

  /** Vela's: another object on the same histogram, as the structured clone is. */
  share(): Histogram {
    const histogram = bare();
    native.share(histogram, this);
    return histogram;
  }

  count(): number { return native.measure(this, Measure.Count); }
  countBigInt(): bigint { return native.measureBigInt(this, Measure.Count); }
  min(): number { return native.measure(this, Measure.Min); }
  minBigInt(): bigint { return native.measureBigInt(this, Measure.Min); }
  max(): number { return native.measure(this, Measure.Max); }
  maxBigInt(): bigint { return native.measureBigInt(this, Measure.Max); }
  mean(): number { return native.measure(this, Measure.Mean); }
  exceeds(): number { return native.measure(this, Measure.Exceeds); }
  exceedsBigInt(): bigint { return native.measureBigInt(this, Measure.Exceeds); }
  stddev(): number { return native.measure(this, Measure.Stddev); }
  skewness(): number { return native.measure(this, Measure.Skewness); }
  kurtosis(): number { return native.measure(this, Measure.Kurtosis); }
  ewmaMean(): number { return native.measure(this, Measure.EwmaMean); }
  ewmaStddev(): number { return native.measure(this, Measure.EwmaStddev); }
  ewmaErrorRate(): number { return native.measure(this, Measure.EwmaErrorRate); }
  resetCount(): number { return native.measure(this, Measure.ResetCount); }

  record(value: number | bigint): void {
    if (!native.record(this, value)) throw outOfRange('value');
  }

  recordCorrected(value: number | bigint, expectedInterval: number | bigint): void {
    const wrong = native.recordCorrected(this, value, expectedInterval);
    if (wrong !== 0) throw outOfRange(wrong === 1 ? 'value' : 'expected_interval');
  }

  recordDelta(): void { native.recordDelta(this); }
  reset(): void { native.reset(this); }
  add(other: Histogram): number { return native.add(this, other); }
  subtract(other: Histogram): number { return native.subtract(this, other); }
  cdf(value: number): number { return native.cdf(this, value); }
  countAt(value: number): number { return native.countAt(this, value); }
  percentile(percentile: number): number { return native.percentile(this, percentile); }
  percentileBigInt(percentile: number): bigint { return native.percentileBigInt(this, percentile); }

  percentiles(map: Map<number, number>): void {
    const { 0: keys, 1: values } = native.percentiles(this);
    fill(map, keys, values, Number);
  }

  percentilesBigInt(map: Map<number, bigint>): void {
    const { 0: keys, 1: values } = native.percentiles(this);
    fill(map, keys, values, same);
  }

  percentilesAt(map: Map<number, number>, percentiles: Float64Array): void {
    fill(map, percentiles, native.percentilesAt(this, percentiles), Number);
  }

  linearBuckets(step: number, map: Map<number, number>): void {
    const { 0: keys, 1: values } = native.linearBuckets(this, step);
    fill(map, keys, values, Number);
  }

  logBuckets(first: number, base: number, map: Map<number, number>): void {
    const { 0: keys, 1: values } = native.logBuckets(this, first, base);
    fill(map, keys, values, Number);
  }

  meanCI(confidence: number): number[] { return native.meanCI(this, confidence); }
  percentileCI(percentile: number, confidence: number): number[] { return native.percentileCI(this, percentile, confidence); }
  ksTest(other: Histogram): number { return native.ksTest(this, other); }
  welchTest(other: Histogram, confidence: number): number[] { return native.welchTest(this, other, confidence); }
  mannWhitneyTest(other: Histogram): number[] { return native.mannWhitneyTest(this, other); }
  cohensD(other: Histogram): number { return native.cohensD(this, other); }
  cliffsD(other: Histogram): number { return native.cliffsD(this, other); }
  export(): Uint8Array { return native.exportBytes(this); }

  snapshot(): Histogram {
    const histogram = bare();
    native.snapshot(histogram, this);
    return histogram;
  }

  diff(other: Histogram): Histogram {
    const histogram = bare();
    switch (native.diff(histogram, this, other)) {
      case 0:
        return histogram;
      case 1:
        throw nativeError(TypeError, 'ERR_INVALID_ARG_VALUE', 'other must have the same configuration as the histogram');
      case 2:
        throw nativeError(Error, 'ERR_INVALID_STATE', 'Values were removed from the histogram after other was taken');
      default:
        throw nativeError(TypeError, 'ERR_INVALID_ARG_VALUE', 'other contains values that are not in the histogram');
    }
  }

  qrde(probabilities: Float64Array, mode: number, cache: boolean): Promise<QrdeResult> {
    const taken = {};
    const { 0: count, 1: bucketCount } = native.buckets(taken, this, cache);
    return PromisePrototypeThen(
      native.qrde(taken, probabilities, mode),
      ({ 0: quantiles, 1: densities, 2: corrections }): QrdeResult => ({
        __proto__: null,
        probabilities,
        quantiles,
        densities,
        count,
        bucketCount,
        corrections,
        dequantize: dequantizations[mode],
      } as QrdeResult),
    );
  }
}

/** A histogram that the event loop fills between `start` and `stop`. */
class IntervalHistogram extends Histogram {
  readonly #resolution: number | undefined;
  #monitor = 0;

  constructor(resolution: number | undefined, lowest: bigint, highest: bigint, figures: number) {
    super(lowest, highest, figures);
    this.#resolution = resolution;
  }

  start(): void {
    if (this.#monitor === 0) this.#monitor = startMonitor(this, this.#resolution);
  }

  stop(): void {
    if (this.#monitor !== 0) stopMonitor(this.#monitor);
    this.#monitor = 0;
  }
}

function createELDHistogram(
  resolution: number,
  samplePerIteration: boolean,
  lowest: bigint,
  highest: bigint,
  figures: number,
): IntervalHistogram {
  return new IntervalHistogram(samplePerIteration ? undefined : resolution, lowest, highest, figures);
}

class SlidingWindowHistogram {
  constructor(
    lowest: number | bigint,
    highest: number | bigint,
    figures: number,
    chunks: number,
    timeBased: boolean,
    rotateAt: bigint,
  ) {
    checkCreated(native.createWindow(this, lowest, highest, figures, chunks, timeBased, rotateAt));
  }

  record(value: number | bigint): void {
    if (!native.recordInWindow(this, value)) throw outOfRange('value');
  }

  snapshot(): Histogram {
    const histogram = bare();
    native.windowSnapshot(histogram, this);
    return histogram;
  }

  reset(): void { native.resetWindow(this); }
}

/** How many observers there are, by NODE_PERFORMANCE_ENTRY_TYPE_*. */
const observerCounts = new Uint32Array(6);

type ObserverCallback = (name: string, type: string, startTime: number, duration: number, details?: object) => void;
let observer: ObserverCallback | undefined;

function setupObservers(callback: ObserverCallback): void {
  observer = callback;
}

/** Tells the observers of an entry. */
function notify(name: string, type: string, startTime: number, duration: number, details?: object): void {
  observer?.(name, type, startTime, duration, details);
}

let listening = false;
/** Those the observers have not heard of: they do so from the event loop. */
let untold: GarbageCollection[] = [];

function noteCollection(collection: GarbageCollection): void {
  // Read by another listener, the loop has none left to tell of.
  if (untold.length === 0) internalBinding('vela_loop').setNativeImmediate(notifyCollections);
  ArrayPrototypePush(untold, collection);
}

function notifyCollections(): void {
  const collections = untold;
  untold = [];
  for (let i = 0; i < collections.length; i++) {
    if (observerCounts[constants.NODE_PERFORMANCE_ENTRY_TYPE_GC] === 0) return;
    const { began, took, requested } = collections[i];
    // Vela's collector has one kind: all of the heap.
    notify('gc', 'gc', (began - timeOrigin()) / 1e6, took / 1e6, {
      kind: constants.NODE_PERFORMANCE_GC_MAJOR,
      flags: requested ? constants.NODE_PERFORMANCE_GC_FLAGS_FORCED : constants.NODE_PERFORMANCE_GC_FLAGS_NO,
    });
  }
}

function updateGarbageCollectionTracking(): void {
  const wanted = observerCounts[constants.NODE_PERFORMANCE_ENTRY_TYPE_GC] > 0;
  if (wanted === listening) return;
  listening = wanted;
  if (!wanted) {
    ignoreCollections(noteCollection);
    return;
  }
  internalBinding('vela_loop').setCollectionHook(tellCollections);
  listenToCollections(noteCollection);
}

const uvMetricsBuffer = new Float64Array(3);
const uvMetricsBigIntBuffer = new BigUint64Array(3);

/** Fills both buffers: the loop's iterations, its events, and those that waited for it. */
function uvMetricsInfo(): void {
  const metrics = loopMetrics();
  for (let i = 0; i < 3; i++) {
    uvMetricsBuffer[i] = metrics[i];
    uvMetricsBigIntBuffer[i] = BigInt(metrics[i]);
  }
}

export {
  Histogram,
  SlidingWindowHistogram,
  constants,
  createELDHistogram,
  loopIdleTime,
  markBootstrapComplete,
  milestones,
  notify,
  now,
  observerCounts,
  setupObservers,
  updateGarbageCollectionTracking,
  uvMetricsBigIntBuffer,
  uvMetricsBuffer,
  uvMetricsInfo,
};
export type { Histogram as NativeHistogram, IntervalHistogram, QrdeResult, SlidingWindowHistogram as NativeSlidingWindow };
