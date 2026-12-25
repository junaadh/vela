// Ported from Node.js v26.12.1, lib/internal/perf/event_loop_delay.js (MIT: see crates/vela-node/LICENSE).
// The code is Node's; Vela's changes are types, ES module imports and exports in place of
// `require` and `module.exports`, and what a `Vela:` comment says.

import { codes } from 'node:internal/errors';
import { createELDHistogram, type IntervalHistogram } from 'vela:node/performance_binding';
import { validateBoolean, validateInteger, validateObject } from 'node:internal/validators';
import {
  Histogram,
  kHandle,
  kMaxInt64,
  kSkipThrow,
  validateHistogramOptions,
} from 'node:internal/histogram';
import { kEmptyObject } from 'node:internal/util';

const {
  BigInt,
  Symbol,
} = primordials;
const SymbolDispose: typeof globalThis.Symbol.dispose = primordials.SymbolDispose;

const {
  ERR_ILLEGAL_CONSTRUCTOR,
  ERR_INVALID_THIS,
} = codes;

interface MonitorOptions {
  samplePerIteration?: boolean;
  resolution?: number;
  lowest?: number | bigint;
  highest?: number | bigint;
  figures?: number;
}

const kEnabled: unique symbol = Symbol('kEnabled') as typeof kEnabled;

// Default histogram options. The lowest discernible delay is in nanoseconds,
// and its default depends on the sampling mode.
const kDefaultIntervalLowest = 1000;
const kDefaultIterationLowest = 1;
const kDefaultFigures = 3;

class ELDHistogram extends Histogram {
  declare [kEnabled]?: boolean;
  declare [kHandle]: IntervalHistogram;

  constructor(skipThrowSymbol: symbol | undefined = undefined) {
    if (skipThrowSymbol !== kSkipThrow) {
      throw new ERR_ILLEGAL_CONSTRUCTOR();
    }
    super(skipThrowSymbol);
  }

  /**
   * @returns {boolean}
   */
  enable(): boolean {
    if (this[kEnabled] === undefined)
      throw new ERR_INVALID_THIS('ELDHistogram');
    if (this[kEnabled]) return false;
    this[kEnabled] = true;
    this[kHandle].start();
    return true;
  }

  /**
   * @returns {boolean}
   */
  disable(): boolean {
    if (this[kEnabled] === undefined)
      throw new ERR_INVALID_THIS('ELDHistogram');
    if (!this[kEnabled]) return false;
    this[kEnabled] = false;
    this[kHandle].stop();
    return true;
  }

  [SymbolDispose](): void {
    this.disable();
  }
}

/**
 * @param {{
 *   samplePerIteration? : boolean,
 *   resolution? : number,
 *   lowest? : number|bigint,
 *   highest? : number|bigint,
 *   figures? : number,
 * }} [options]
 * @returns {ELDHistogram}
 */
function monitorEventLoopDelay(options: MonitorOptions = kEmptyObject): ELDHistogram {
  validateObject(options, 'options');

  const { samplePerIteration = false, resolution = 10 } = options;
  validateBoolean(samplePerIteration, 'options.samplePerIteration');
  validateInteger(resolution, 'options.resolution', 1);

  const {
    lowest = samplePerIteration ?
      kDefaultIterationLowest : kDefaultIntervalLowest,
    highest = kMaxInt64,
    figures = kDefaultFigures,
  } = options;
  validateHistogramOptions(lowest, highest, figures);

  // Throws if the native histogram cannot be created with these options.
  const handle = createELDHistogram(
    resolution, samplePerIteration, BigInt(lowest), BigInt(highest), figures);

  const histogram = new ELDHistogram(kSkipThrow);
  histogram[kEnabled] = false;
  histogram[kHandle] = handle;
  return histogram;
}

export default monitorEventLoopDelay;
