// Ported from Node.js v26.12.1, lib/internal/histogram.js (MIT: see crates/vela-node/LICENSE).
// The code is Node's; Vela's changes are types, ES module imports and exports in place of
// `require` and `module.exports`, and what a `Vela:` comment says.

import {
  Histogram as _Histogram,
  SlidingWindowHistogram as _SlidingWindowHistogram,
  type NativeHistogram,
  type NativeSlidingWindow,
  type QrdeResult,
} from 'vela:node/performance_binding';
import { codes } from 'node:internal/errors';
import { messaging_copy_symbol } from 'node:internal/per_context/domexception';
import { markAsUncloneable } from 'node:internal/uncloneable';
import { customInspectSymbol as kInspect, kEmptyObject } from 'node:internal/util';
import { inspect } from 'node:internal/util/inspect';
import type { InspectOptions } from 'node:internal/perf/performance_entry';
import {
  validateArray,
  validateBoolean,
  validateInteger,
  validateNumber,
  validateObject,
  validateOneOf,
} from 'node:internal/validators';
import { isUint8Array } from 'node:internal/util/types';

const {
  BigInt,
  Float64Array,
  Map,
  MapPrototypeEntries,
  NumberIsNaN,
  NumberMAX_SAFE_INTEGER,
  ObjectFromEntries,
  Symbol,
} = primordials;

const {
  ERR_ILLEGAL_CONSTRUCTOR,
  ERR_INVALID_ARG_TYPE,
  ERR_INVALID_ARG_VALUE,
  ERR_INVALID_THIS,
  ERR_OUT_OF_RANGE,
} = codes;

interface ConfidenceOptions {
  confidence?: number;
}

type Interval<Key extends string> = { [K in Key | 'lower' | 'upper']: number } & { __proto__?: null };

interface WelchTest {
  __proto__?: null;
  tStatistic: number;
  degreesOfFreedom: number;
  pValue: number;
  confidenceInterval: { __proto__?: null; lower: number; upper: number };
}

interface MannWhitneyTest {
  __proto__?: null;
  uStatistic: number;
  zScore: number;
  pValue: number;
}

interface QrdeOptions {
  bins?: number;
  probabilities?: number[];
  dequantize?: 'none' | 'hdr' | 'all';
  cache?: boolean;
}

interface LayoutOptions {
  lowest?: number | bigint;
  highest?: number | bigint;
  figures?: number;
}

interface HistogramOptions extends LayoutOptions {
  halfLife?: number;
  threshold?: number;
}

interface SlidingWindowOptions extends LayoutOptions {
  chunks: number;
  chunkDuration?: number;
  recordsPerChunk?: number;
}

const kDestroy: unique symbol = Symbol('kDestroy') as typeof kDestroy;
const kHandle: unique symbol = Symbol('kHandle') as typeof kHandle;
const kRecordable: unique symbol = Symbol('kRecordable') as typeof kRecordable;
const kSlidingWindowHandle: unique symbol = Symbol('kSlidingWindowHandle') as typeof kSlidingWindowHandle;
const kQrdeDequantizationModes = ['none', 'hdr', 'all'];
const kMaxSlidingWindowHistogramChunks = 1024;
const kMaxChunkDuration = 18_446_744_073_709;
const kMaxInt64 = 9_223_372_036_854_775_807n;


function isHistogram(object: unknown): object is Histogram {
  return (object as Histogram | null | undefined)?.[kHandle] !== undefined;
}

const kSkipThrow: unique symbol = Symbol('kSkipThrow') as typeof kSkipThrow;

class Histogram {
  declare [kHandle]: NativeHistogram | null | undefined;

  constructor(skipThrowSymbol: symbol | undefined = undefined) {
    if (skipThrowSymbol !== kSkipThrow) {
      throw new ERR_ILLEGAL_CONSTRUCTOR();
    }
  }

  [kInspect](depth: number, options: InspectOptions): unknown {
    if (depth < 0)
      return this;

    const opts = {
      ...options,
      depth: options.depth == null ? null : options.depth - 1,
    };

    return `Histogram ${inspect({
      min: this.min,
      max: this.max,
      mean: this.mean,
      exceeds: this.exceeds,
      stddev: this.stddev,
      skewness: this.skewness,
      kurtosis: this.kurtosis,
      count: this.count,
      percentiles: this.percentiles,
    }, opts)}`;
  }

  /**
   * @readonly
   * @type {number}
   */
  get count(): number | undefined {
    if (!isHistogram(this))
      throw new ERR_INVALID_THIS('Histogram');
    return this[kHandle]?.count();
  }

  /**
   * @readonly
   * @type {bigint}
   */
  get countBigInt(): bigint | undefined {
    if (!isHistogram(this))
      throw new ERR_INVALID_THIS('Histogram');
    return this[kHandle]?.countBigInt();
  }

  /**
   * Returns the probability that a recorded value will exceed `value`
   * (the complement of the cumulative distribution function).
   * @param {number} value
   * @returns {number} A value between 0.0 and 1.0.
   */
  ccdf(value: number): number {
    if (!isHistogram(this))
      throw new ERR_INVALID_THIS('Histogram');
    validateNumber(value, 'value');
    return 1 - (this[kHandle]?.cdf(value) as number);
  }

  /**
   * Returns the cumulative distribution function (CDF) value for the
   * given value, representing the probability that a recorded value
   * will be less than or equal to `value`.
   * @param {number} value
   * @returns {number} A value between 0.0 and 1.0.
   */
  cdf(value: number): number | undefined {
    if (!isHistogram(this))
      throw new ERR_INVALID_THIS('Histogram');
    validateNumber(value, 'value');
    return this[kHandle]?.cdf(value);
  }

  /**
   * Returns the number of recorded values that fall within the
   * equivalent value range of the given value.
   * @param {number} value
   * @returns {number}
   */
  countAt(value: number): number | undefined {
    if (!isHistogram(this))
      throw new ERR_INVALID_THIS('Histogram');
    validateNumber(value, 'value');
    return this[kHandle]?.countAt(value);
  }

  /**
   * @readonly
   * @type {number}
   */
  get min(): number | undefined {
    if (!isHistogram(this))
      throw new ERR_INVALID_THIS('Histogram');
    return this[kHandle]?.min();
  }

  /**
   * @readonly
   * @type {bigint}
   */
  get minBigInt(): bigint | undefined {
    if (!isHistogram(this))
      throw new ERR_INVALID_THIS('Histogram');
    return this[kHandle]?.minBigInt();
  }

  /**
   * @readonly
   * @type {number}
   */
  get max(): number | undefined {
    if (!isHistogram(this))
      throw new ERR_INVALID_THIS('Histogram');
    return this[kHandle]?.max();
  }

  /**
   * @readonly
   * @type {bigint}
   */
  get maxBigInt(): bigint | undefined {
    if (!isHistogram(this))
      throw new ERR_INVALID_THIS('Histogram');
    return this[kHandle]?.maxBigInt();
  }

  /**
   * @readonly
   * @type {number}
   */
  get mean(): number | undefined {
    if (!isHistogram(this))
      throw new ERR_INVALID_THIS('Histogram');
    return this[kHandle]?.mean();
  }

  /**
   * Returns a confidence interval for the mean using Student's t-distribution.
   * @param {{ confidence?: number }} [options]
   * @returns {{ mean: number, lower: number, upper: number }}
   */
  meanCI(options: ConfidenceOptions = kEmptyObject): Interval<'mean'> | undefined {
    if (!isHistogram(this))
      throw new ERR_INVALID_THIS('Histogram');
    validateObject(options, 'options');
    const { confidence = 0.95 } = options;
    validateNumber(confidence, 'options.confidence');
    if (NumberIsNaN(confidence) || confidence <= 0 || confidence >= 1)
      throw new ERR_OUT_OF_RANGE('options.confidence',
                                 '> 0 && < 1', confidence);
    const result = this[kHandle]?.meanCI(confidence);
    if (result === undefined) return undefined;
    return {
      __proto__: null,
      mean: result[0],
      lower: result[1],
      upper: result[2],
    };
  }

  /**
   * @readonly
   * @type {number}
   */
  get exceeds(): number | undefined {
    if (!isHistogram(this))
      throw new ERR_INVALID_THIS('Histogram');
    return this[kHandle]?.exceeds();
  }

  /**
   * @readonly
   * @type {bigint}
   */
  get exceedsBigInt(): bigint | undefined {
    if (!isHistogram(this))
      throw new ERR_INVALID_THIS('Histogram');
    return this[kHandle]?.exceedsBigInt();
  }

  /**
   * Serializes the histogram to a CBOR-encoded Uint8Array suitable for
   * transmission or storage. The data can be reconstructed into a new
   * histogram using `importHistogram()`.
   * @returns {Uint8Array}
   */
  export(): Uint8Array | undefined {
    if (!isHistogram(this))
      throw new ERR_INVALID_THIS('Histogram');
    return this[kHandle]?.export();
  }

  /**
   * Returns the exponentially weighted moving average of recorded values.
   * Only active when the histogram was created with a `halfLife` option.
   * Returns 0 when EWMA is not enabled or no values have been recorded.
   * @readonly
   * @type {number}
   */
  get ewmaMean(): number | undefined {
    if (!isHistogram(this))
      throw new ERR_INVALID_THIS('Histogram');
    return this[kHandle]?.ewmaMean();
  }

  /**
   * Returns the exponentially weighted moving standard deviation.
   * Only active when the histogram was created with a `halfLife` option.
   * Returns 0 when EWMA is not enabled or no values have been recorded.
   * @readonly
   * @type {number}
   */
  get ewmaStddev(): number | undefined {
    if (!isHistogram(this))
      throw new ERR_INVALID_THIS('Histogram');
    return this[kHandle]?.ewmaStddev();
  }

  /**
   * Returns the EWMA-smoothed error rate: the probability of a recorded
   * value exceeding the configured `threshold`. Only active when the
   * histogram was created with both `halfLife` and `threshold` options.
   * Returns 0 when not enabled or no values have been recorded.
   * @readonly
   * @type {number}
   */
  get ewmaErrorRate(): number | undefined {
    if (!isHistogram(this))
      throw new ERR_INVALID_THIS('Histogram');
    return this[kHandle]?.ewmaErrorRate();
  }

  /**
   * Returns the SLO burn rate: how fast the error budget is being consumed.
   * A burn rate of 1 means the budget will be exactly exhausted over the
   * SLO window. A burn rate of 10 means it is being consumed 10x faster.
   * Requires `halfLife` and `threshold` to be configured.
   * @param {number} sloTarget - The SLO target as a fraction (e.g. 0.999
   *   for 99.9%).
   * @returns {number}
   */
  burnRate(sloTarget: number): number | undefined {
    if (!isHistogram(this))
      throw new ERR_INVALID_THIS('Histogram');
    validateNumber(sloTarget, 'sloTarget');
    if (NumberIsNaN(sloTarget) || sloTarget <= 0 || sloTarget >= 1)
      throw new ERR_OUT_OF_RANGE('sloTarget', '> 0 && < 1', sloTarget);
    const errorRate = this[kHandle]?.ewmaErrorRate();
    if (errorRate === undefined) return undefined;
    const errorBudget = 1 - sloTarget;
    return errorRate / errorBudget;
  }

  /**
   * Returns the Kolmogorov-Smirnov test statistic comparing this
   * histogram's distribution to another's. Returns a value between
   * 0.0 (identical distributions) and 1.0 (completely disjoint).
   * @param {Histogram} other
   * @returns {number}
   */
  ksTest(other: Histogram): number | undefined {
    if (!isHistogram(this))
      throw new ERR_INVALID_THIS('Histogram');
    if (!isHistogram(other))
      throw new ERR_INVALID_ARG_TYPE('other', 'Histogram', other);
    return this[kHandle]?.ksTest(other[kHandle] as NativeHistogram);
  }

  /**
   * Performs Welch's t-test comparing this histogram to another.
   * Returns an object with the t-statistic, degrees of freedom,
   * two-tailed p-value, and confidence interval on the difference
   * of means.
   * @param {Histogram} other
   * @param {{ confidence?: number }} [options]
   * @returns {{ tStatistic: number, degreesOfFreedom: number,
   *             pValue: number,
   *             confidenceInterval: { lower: number, upper: number } }}
   */
  welchTest(other: Histogram, options: ConfidenceOptions = kEmptyObject): WelchTest | undefined {
    if (!isHistogram(this))
      throw new ERR_INVALID_THIS('Histogram');
    if (!isHistogram(other))
      throw new ERR_INVALID_ARG_TYPE('other', 'Histogram', other);
    validateObject(options, 'options');
    const { confidence = 0.95 } = options;
    validateNumber(confidence, 'options.confidence');
    if (NumberIsNaN(confidence) || confidence <= 0 || confidence >= 1)
      throw new ERR_OUT_OF_RANGE('options.confidence',
                                 '> 0 && < 1', confidence);
    const result = this[kHandle]?.welchTest(other[kHandle] as NativeHistogram, confidence);
    if (result === undefined) return undefined;
    return {
      __proto__: null,
      tStatistic: result[0],
      degreesOfFreedom: result[1],
      pValue: result[2],
      confidenceInterval: {
        __proto__: null,
        lower: result[3],
        upper: result[4],
      },
    };
  }

  /**
   * Performs a Mann-Whitney U test comparing this histogram to
   * another. Returns an object with the U statistic, z-score,
   * and two-tailed p-value (normal approximation).
   * @param {Histogram} other
   * @returns {{ uStatistic: number, zScore: number, pValue: number }}
   */
  mannWhitneyTest(other: Histogram): MannWhitneyTest | undefined {
    if (!isHistogram(this))
      throw new ERR_INVALID_THIS('Histogram');
    if (!isHistogram(other))
      throw new ERR_INVALID_ARG_TYPE('other', 'Histogram', other);
    const result = this[kHandle]?.mannWhitneyTest(other[kHandle] as NativeHistogram);
    if (result === undefined) return undefined;
    return {
      __proto__: null,
      uStatistic: result[0],
      zScore: result[1],
      pValue: result[2],
    };
  }

  /**
   * Computes Cohen's d effect size comparing this histogram to
   * another. Uses the pooled standard deviation. Positive values
   * indicate this histogram has a higher mean.
   * @param {Histogram} other
   * @returns {number}
   */
  cohensD(other: Histogram): number | undefined {
    if (!isHistogram(this))
      throw new ERR_INVALID_THIS('Histogram');
    if (!isHistogram(other))
      throw new ERR_INVALID_ARG_TYPE('other', 'Histogram', other);
    return this[kHandle]?.cohensD(other[kHandle] as NativeHistogram);
  }

  /**
   * Computes Cliff's delta comparing this histogram to another.
   * Returns a value between -1 and 1. Positive values indicate
   * this histogram tends to produce larger values.
   * @param {Histogram} other
   * @returns {number}
   */
  cliffsD(other: Histogram): number | undefined {
    if (!isHistogram(this))
      throw new ERR_INVALID_THIS('Histogram');
    if (!isHistogram(other))
      throw new ERR_INVALID_ARG_TYPE('other', 'Histogram', other);
    return this[kHandle]?.cliffsD(other[kHandle] as NativeHistogram);
  }

  /**
   * Returns the excess kurtosis of the recorded values, a measure of
   * the heaviness of the distribution's tails. A positive value indicates
   * heavier tails (more outliers) than a normal distribution.
   * @readonly
   * @type {number}
   */
  get kurtosis(): number | undefined {
    if (!isHistogram(this))
      throw new ERR_INVALID_THIS('Histogram');
    return this[kHandle]?.kurtosis();
  }

  /**
   * Returns a {Map} containing the histogram data bucketed into
   * linearly-spaced intervals of `stepSize`.
   * @param {number} stepSize The width of each linear bucket.
   * @returns {Map<number,number>}
   */
  linearBuckets(stepSize: number): Map<number, number> {
    if (!isHistogram(this))
      throw new ERR_INVALID_THIS('Histogram');
    validateInteger(stepSize, 'stepSize', 1);
    const map = new Map();
    this[kHandle]?.linearBuckets(stepSize, map);
    return map;
  }

  /**
   * Returns a {Map} containing the histogram data bucketed into
   * logarithmically-spaced intervals.
   * @param {number} firstBucket The value of the first bucket boundary.
   * @param {number} base The logarithmic base for bucket width growth.
   * @returns {Map<number,number>}
   */
  logBuckets(firstBucket: number, base: number): Map<number, number> {
    if (!isHistogram(this))
      throw new ERR_INVALID_THIS('Histogram');
    validateInteger(firstBucket, 'firstBucket', 1);
    validateNumber(base, 'base');
    if (base <= 1)
      throw new ERR_OUT_OF_RANGE('base', '> 1', base);
    const map = new Map();
    this[kHandle]?.logBuckets(firstBucket, base, map);
    return map;
  }

  /**
   * Returns the skewness of the recorded values, a measure of the
   * asymmetry of the distribution. A positive value indicates a
   * right-skewed distribution (longer right tail).
   * @readonly
   * @type {number}
   */
  get skewness(): number | undefined {
    if (!isHistogram(this))
      throw new ERR_INVALID_THIS('Histogram');
    return this[kHandle]?.skewness();
  }

  /**
   * @readonly
   * @type {number}
   */
  get stddev(): number | undefined {
    if (!isHistogram(this))
      throw new ERR_INVALID_THIS('Histogram');
    return this[kHandle]?.stddev();
  }

  /**
   * @param {number} percentile
   * @returns {number}
   */
  percentile(percentile: number): number | undefined {
    if (!isHistogram(this))
      throw new ERR_INVALID_THIS('Histogram');
    validateNumber(percentile, 'percentile');
    if (NumberIsNaN(percentile) || percentile <= 0 || percentile > 100)
      throw new ERR_OUT_OF_RANGE('percentile', '> 0 && <= 100', percentile);

    return this[kHandle]?.percentile(percentile);
  }

  /**
   * @param {number} percentile
   * @returns {bigint}
   */
  percentileBigInt(percentile: number): bigint | undefined {
    if (!isHistogram(this))
      throw new ERR_INVALID_THIS('Histogram');
    validateNumber(percentile, 'percentile');
    if (NumberIsNaN(percentile) || percentile <= 0 || percentile > 100)
      throw new ERR_OUT_OF_RANGE('percentile', '> 0 && <= 100', percentile);

    return this[kHandle]?.percentileBigInt(percentile);
  }

  /**
   * Returns a confidence interval for the given percentile using the
   * exact binomial method. The result contains the point estimate and
   * the lower/upper bounds of the interval.
   * @param {number} percentile
   * @param {{ confidence?: number }} [options]
   * @returns {{ value: number, lower: number, upper: number }}
   */
  percentileCI(percentile: number, options: ConfidenceOptions = kEmptyObject): Interval<'value'> | undefined {
    if (!isHistogram(this))
      throw new ERR_INVALID_THIS('Histogram');
    validateNumber(percentile, 'percentile');
    if (NumberIsNaN(percentile) || percentile <= 0 || percentile > 100)
      throw new ERR_OUT_OF_RANGE('percentile', '> 0 && <= 100', percentile);
    validateObject(options, 'options');
    const { confidence = 0.95 } = options;
    validateNumber(confidence, 'options.confidence');
    if (NumberIsNaN(confidence) || confidence <= 0 || confidence >= 1)
      throw new ERR_OUT_OF_RANGE('options.confidence',
                                 '> 0 && < 1', confidence);
    const result = this[kHandle]?.percentileCI(percentile, confidence);
    if (result === undefined) return undefined;
    return {
      __proto__: null,
      value: result[0],
      lower: result[1],
      upper: result[2],
    };
  }

  /**
   * @readonly
   * @type {Map<number,number>}
   */
  get percentiles(): Map<number, number> {
    if (!isHistogram(this))
      throw new ERR_INVALID_THIS('Histogram');
    const map = new Map();
    this[kHandle]?.percentiles(map);
    return map;
  }

  /**
   * @readonly
   * @type {Map<number,bigint>}
   */
  get percentilesBigInt(): Map<number, bigint> {
    if (!isHistogram(this))
      throw new ERR_INVALID_THIS('Histogram');
    const map = new Map();
    this[kHandle]?.percentilesBigInt(map);
    return map;
  }

  /**
   * Returns a {Map} of values at the specified percentiles, computed
   * in a single efficient pass over the histogram.
   * @param {number[]} percentiles Array of percentile values (0, 100].
   * @returns {Map<number,number>}
   */
  percentilesAt(percentiles: number[]): Map<number, number> {
    if (!isHistogram(this))
      throw new ERR_INVALID_THIS('Histogram');
    validateArray(percentiles, 'percentiles');
    for (let i = 0; i < percentiles.length; i++) {
      validateNumber(percentiles[i], `percentiles[${i}]`);
      if (NumberIsNaN(percentiles[i]) ||
          percentiles[i] <= 0 || percentiles[i] > 100)
        throw new ERR_OUT_OF_RANGE(
          `percentiles[${i}]`, '> 0 && <= 100', percentiles[i]);
    }
    const sorted = [...percentiles].sort((a, b) => a - b);
    const input = new Float64Array(sorted);
    const map = new Map();
    this[kHandle]?.percentilesAt(map, input);
    return map;
  }

  /**
   * Builds a quantile-respectful density estimate using Harrell-Davis
   * quantiles. Values can be spread deterministically within their HDR
   * equivalent-value ranges to reduce quantization artifacts.
   * @param {{ bins?: number, probabilities?: number[],
   *   dequantize?: 'none'|'hdr'|'all', cache?: boolean }} [options]
   * @returns {Promise<{
   *   probabilities: Float64Array,
   *   quantiles: Float64Array,
   *   densities: Float64Array,
   *   count: bigint,
   *   bucketCount: number,
   *   corrections: number,
   *   dequantize: 'none'|'hdr'|'all',
   * }>}
   */
  qrde(options: QrdeOptions = kEmptyObject): Promise<QrdeResult> | undefined {
    if (!isHistogram(this))
      throw new ERR_INVALID_THIS('Histogram');
    validateObject(options, 'options');
    const { bins, probabilities, dequantize = 'hdr', cache = false } = options;
    if (bins !== undefined && probabilities !== undefined) {
      throw new ERR_INVALID_ARG_VALUE(
        'options', options, '"bins" and "probabilities" are mutually exclusive');
    }

    let boundaries: Float64Array;
    if (probabilities === undefined) {
      const binCount = bins ?? 100;
      validateInteger(binCount, 'options.bins', 1, 1000);
      boundaries = new Float64Array(binCount + 1);
      for (let i = 0; i <= binCount; i++) boundaries[i] = i / binCount;
    } else {
      validateArray(probabilities, 'options.probabilities', 2);
      const length = probabilities.length;
      if (length > 1001) {
        throw new ERR_OUT_OF_RANGE(
          'options.probabilities.length', '>= 2 && <= 1001', length);
      }

      boundaries = new Float64Array(length);
      let previous = -1;
      for (let i = 0; i < length; i++) {
        const probability = probabilities[i];
        validateNumber(probability, `options.probabilities[${i}]`, 0, 1);
        if (probability <= previous) {
          throw new ERR_INVALID_ARG_VALUE(
            'options.probabilities', probabilities, 'must be strictly increasing');
        }
        boundaries[i] = probability;
        previous = probability;
      }
      if (boundaries[0] !== 0 || boundaries[length - 1] !== 1) {
        throw new ERR_INVALID_ARG_VALUE(
          'options.probabilities', probabilities, 'must start with 0 and end with 1');
      }
    }

    validateOneOf(dequantize,
                  'options.dequantize', kQrdeDequantizationModes);
    validateBoolean(cache, 'options.cache');
    let mode = 0;
    if (dequantize === 'hdr') mode = 1;
    else if (dequantize === 'all') mode = 2;
    return this[kHandle]?.qrde(boundaries, mode, cache);
  }

  /**
   * @returns {void}
   */
  reset(): void {
    if (!isHistogram(this))
      throw new ERR_INVALID_THIS('Histogram');
    this[kHandle]?.reset();
  }

  /**
   * The number of times values have been removed from the histogram by
   * `reset()` or `subtract()`.
   * @readonly
   * @type {number}
   */
  get resetCount(): number | undefined {
    if (!isHistogram(this))
      throw new ERR_INVALID_THIS('Histogram');
    return this[kHandle]?.resetCount();
  }

  /**
   * Returns a new, independent histogram containing a copy of this
   * histogram's current state. Values cannot be recorded into the returned
   * histogram.
   * @returns {Histogram}
   */
  snapshot(): Histogram {
    if (!isHistogram(this))
      throw new ERR_INVALID_THIS('Histogram');
    return newClonedHistogram((this[kHandle] as NativeHistogram).snapshot());
  }

  /**
   * Returns a new histogram containing the values recorded in this histogram
   * after `other`, an earlier snapshot of it, was taken.
   * @param {Histogram} other
   * @returns {Histogram}
   */
  diff(other: Histogram): Histogram {
    if (!isHistogram(this))
      throw new ERR_INVALID_THIS('Histogram');
    if (!isHistogram(other))
      throw new ERR_INVALID_ARG_TYPE('other', 'Histogram', other);
    return newClonedHistogram((this[kHandle] as NativeHistogram).diff(other[kHandle] as NativeHistogram));
  }

  // Vela: the structured clone, another object on the same native histogram.
  [messaging_copy_symbol](): Histogram | undefined {
    return this[kHandle] ? newClonedHistogram(this[kHandle].share()) : undefined;
  }

  toJSON(): object {
    const json = {
      count: this.count,
      min: this.min,
      max: this.max,
      mean: this.mean,
      exceeds: this.exceeds,
      stddev: this.stddev,
      skewness: this.skewness,
      kurtosis: this.kurtosis,
      ewmaMean: this.ewmaMean,
      ewmaStddev: this.ewmaStddev,
      ewmaErrorRate: this.ewmaErrorRate,
      percentiles: ObjectFromEntries(MapPrototypeEntries(this.percentiles)),
    };
    return json;
  }
}

class RecordableHistogram extends Histogram {
  declare [kRecordable]?: boolean;

  constructor(skipThrowSymbol: symbol | undefined = undefined) {
    if (skipThrowSymbol !== kSkipThrow) {
      throw new ERR_ILLEGAL_CONSTRUCTOR();
    }

    super(skipThrowSymbol);
  }

  /**
   * @param {number|bigint} val
   * @returns {void}
   */
  record(val: number | bigint): void {
    if (this[kRecordable] === undefined)
      throw new ERR_INVALID_THIS('RecordableHistogram');
    if (typeof val === 'bigint') {
      this[kHandle]?.record(val);
      return;
    }

    validateInteger(val, 'val', 0);

    this[kHandle]?.record(val);
  }

  /**
   * @returns {void}
   */
  recordDelta(): void {
    if (this[kRecordable] === undefined)
      throw new ERR_INVALID_THIS('RecordableHistogram');
    this[kHandle]?.recordDelta();
  }

  /**
   * Records a value with coordinated omission correction, backfilling
   * intermediate values at `expectedInterval` steps between the last
   * recorded value and `val`. This compensates for measurement gaps
   * caused by the system being stalled.
   * @param {number|bigint} val The amount to record.
   * @param {number|bigint} expectedInterval The expected recording interval.
   * @returns {void}
   */
  recordCorrected(val: number | bigint, expectedInterval: number | bigint): void {
    if (this[kRecordable] === undefined)
      throw new ERR_INVALID_THIS('RecordableHistogram');
    if (typeof val === 'bigint') {
      if (typeof expectedInterval !== 'bigint')
        throw new ERR_INVALID_ARG_TYPE(
          'expectedInterval', 'bigint', expectedInterval);
      this[kHandle]?.recordCorrected(val, expectedInterval);
      return;
    }
    validateInteger(val, 'val', 0);
    validateInteger(expectedInterval, 'expectedInterval', 1);
    this[kHandle]?.recordCorrected(val, expectedInterval);
  }

  /**
   * Subtracts the values of `other` from this histogram. Both
   * histograms must have compatible configurations. Counts that would
   * become negative are clamped to zero.
   * @param {RecordableHistogram} other
   */
  subtract(other: RecordableHistogram): void {
    if (this[kRecordable] === undefined)
      throw new ERR_INVALID_THIS('RecordableHistogram');
    if (other[kRecordable] === undefined)
      throw new ERR_INVALID_ARG_TYPE('other', 'RecordableHistogram', other);
    this[kHandle]?.subtract(other[kHandle] as NativeHistogram);
  }

  /**
   * @param {RecordableHistogram} other
   */
  add(other: RecordableHistogram): void {
    if (this[kRecordable] === undefined)
      throw new ERR_INVALID_THIS('RecordableHistogram');
    if (other[kRecordable] === undefined)
      throw new ERR_INVALID_ARG_TYPE('other', 'RecordableHistogram', other);
    this[kHandle]?.add(other[kHandle] as NativeHistogram);
  }

  override [messaging_copy_symbol](): Histogram | undefined {
    return this[kHandle] ? newClonedRecordableHistogram(this[kHandle].share()) : undefined;
  }
}

class SlidingWindowHistogram {
  declare [kSlidingWindowHandle]: NativeSlidingWindow;

  constructor(skipThrowSymbol: symbol | undefined = undefined) {
    if (skipThrowSymbol !== kSkipThrow) {
      throw new ERR_ILLEGAL_CONSTRUCTOR();
    }
  }

  /**
   * @param {number|bigint} val
   * @returns {void}
   */
  record(val: number | bigint): void {
    if (this[kSlidingWindowHandle] === undefined)
      throw new ERR_INVALID_THIS('SlidingWindowHistogram');
    if (typeof val === 'bigint') {
      this[kSlidingWindowHandle].record(val);
      return;
    }

    validateInteger(val, 'val', 0);
    this[kSlidingWindowHandle].record(val);
  }

  /**
   * @returns {Histogram}
   */
  snapshot(): Histogram {
    if (this[kSlidingWindowHandle] === undefined)
      throw new ERR_INVALID_THIS('SlidingWindowHistogram');
    return newClonedHistogram(this[kSlidingWindowHandle].snapshot());
  }

  /**
   * @returns {void}
   */
  reset(): void {
    if (this[kSlidingWindowHandle] === undefined)
      throw new ERR_INVALID_THIS('SlidingWindowHistogram');
    this[kSlidingWindowHandle].reset();
  }
}

// Vela: Node's `ClonedHistogram` and `ClonedRecordableHistogram`, which it calls with `new`.
function newClonedHistogram(handle: NativeHistogram): Histogram {
  const histogram = new Histogram(kSkipThrow);
  histogram[kHandle] = handle;
  return histogram;
}

function newClonedRecordableHistogram(handle: NativeHistogram): RecordableHistogram {
  const histogram = new RecordableHistogram(kSkipThrow);
  histogram[kRecordable] = true;
  histogram[kHandle] = handle;
  histogram.constructor = RecordableHistogram;
  return histogram;
}

function createRecordableHistogram(handle: NativeHistogram): RecordableHistogram {
  return newClonedRecordableHistogram(handle);
}

function validateHistogramOptions(lowest: number | bigint, highest: number | bigint, figures: number): void {
  if (typeof lowest !== 'bigint') {
    validateInteger(lowest, 'options.lowest', 1, NumberMAX_SAFE_INTEGER);
  } else if (lowest < 1n || lowest > kMaxInt64) {
    throw new ERR_OUT_OF_RANGE(
      'options.lowest', `>= 1n && <= ${kMaxInt64}n`, lowest);
  }

  if (typeof highest !== 'bigint') {
    validateInteger(highest, 'options.highest', 1, NumberMAX_SAFE_INTEGER);
  } else if (highest < 1n || highest > kMaxInt64) {
    throw new ERR_OUT_OF_RANGE(
      'options.highest', `>= 1n && <= ${kMaxInt64}n`, highest);
  }

  const minimumHighest = 2n *
    (typeof lowest === 'bigint' ? lowest : BigInt(lowest));
  const highestBigInt = typeof highest === 'bigint' ?
    highest : BigInt(highest);
  if (highestBigInt < minimumHighest) {
    throw new ERR_OUT_OF_RANGE(
      'options.highest', `>= 2 * options.lowest (${minimumHighest}n)`, highest);
  }
  validateInteger(figures, 'options.figures', 1, 5);
}

/**
 * @param {{
 *   lowest? : number,
 *   highest? : number,
 *   figures? : number,
 *   halfLife? : number,
 *   threshold? : number
 * }} [options]
 * @returns {RecordableHistogram}
 */
function createHistogram(options: HistogramOptions = kEmptyObject): RecordableHistogram {
  validateObject(options, 'options');
  const {
    lowest = 1,
    highest = NumberMAX_SAFE_INTEGER,
    figures = 3,
    halfLife = 0,
    threshold = 0,
  } = options;
  validateHistogramOptions(lowest, highest, figures);
  validateNumber(halfLife, 'options.halfLife');
  if (halfLife < 0)
    throw new ERR_OUT_OF_RANGE('options.halfLife', '>= 0', halfLife);
  validateNumber(threshold, 'options.threshold');
  if (threshold < 0)
    throw new ERR_OUT_OF_RANGE('options.threshold', '>= 0', threshold);
  return createRecordableHistogram(
    new _Histogram(lowest, highest, figures, halfLife, threshold));
}

/**
 * @param {{
 *   chunks: number,
 *   chunkDuration? : number,
 *   recordsPerChunk? : number,
 *   lowest? : number|bigint,
 *   highest? : number|bigint,
 *   figures? : number,
 * }} options
 * @returns {SlidingWindowHistogram}
 */
function createSlidingWindowHistogram(options: SlidingWindowOptions): SlidingWindowHistogram {
  validateObject(options, 'options');
  const {
    chunks,
    chunkDuration,
    recordsPerChunk,
    lowest = 1,
    highest = NumberMAX_SAFE_INTEGER,
    figures = 3,
  } = options;

  validateInteger(
    chunks, 'options.chunks', 1, kMaxSlidingWindowHistogramChunks);
  validateHistogramOptions(lowest, highest, figures);

  const timeBased = chunkDuration !== undefined;
  if (timeBased === (recordsPerChunk !== undefined)) {
    throw new ERR_INVALID_ARG_VALUE(
      'options', options,
      'must specify exactly one of "chunkDuration" or "recordsPerChunk"');
  }

  let rotateAt: bigint;
  if (timeBased) {
    validateInteger(
      chunkDuration, 'options.chunkDuration', 1, kMaxChunkDuration);
    rotateAt = BigInt(chunkDuration as number) * 1_000_000n;
  } else {
    validateInteger(
      recordsPerChunk, 'options.recordsPerChunk', 1, NumberMAX_SAFE_INTEGER);
    rotateAt = BigInt(recordsPerChunk as number);
  }

  const histogram = new SlidingWindowHistogram(kSkipThrow);
  markAsUncloneable(histogram);
  histogram[kSlidingWindowHandle] = new _SlidingWindowHistogram(
    lowest, highest, figures, chunks, timeBased, rotateAt);
  return histogram;
}

/**
 * Reconstructs a histogram from a CBOR-encoded Uint8Array previously
 * produced by `histogram.export()`.
 * @param {Uint8Array} data
 * @returns {RecordableHistogram}
 */
function importHistogram(data: Uint8Array): RecordableHistogram {
  if (!isUint8Array(data))
    throw new ERR_INVALID_ARG_TYPE('data', 'Uint8Array', data);
  return createRecordableHistogram(_Histogram.import(data));
}

export {
  Histogram,
  RecordableHistogram,
  SlidingWindowHistogram,
  newClonedHistogram as ClonedHistogram,
  newClonedRecordableHistogram as ClonedRecordableHistogram,
  isHistogram,
  kDestroy,
  kHandle,
  kMaxInt64,
  kSkipThrow,
  createHistogram,
  createSlidingWindowHistogram,
  importHistogram,
  validateHistogramOptions,
};
