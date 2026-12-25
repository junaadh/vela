// Ported from Node.js v26.12.1, lib/internal/perf/timerify.js (MIT: see crates/vela-node/LICENSE).
// The code is Node's; Vela's changes are types, ES module imports and exports in place of
// `require` and `module.exports`, and what a `Vela:` comment says.

import { createPerformanceNodeEntry } from 'node:internal/perf/performance_entry';
import { now } from 'node:internal/perf/utils';
import { validateFunction, validateObject } from 'node:internal/validators';
import { isHistogram, type RecordableHistogram } from 'node:internal/histogram';
import { codes } from 'node:internal/errors';
import { enqueue } from 'node:internal/perf/observe';
import { kEmptyObject } from 'node:internal/util';

const {
  FunctionPrototypeBind,
  MathCeil,
  ObjectDefineProperties,
  ReflectApply,
  ReflectConstruct,
} = primordials;

const { ERR_INVALID_ARG_TYPE } = codes;

/** A promise, or what is like one. */
type Finally<R> = R & { finally(done: () => void): R };

function processComplete(name: string, start: number, args: unknown[], histogram?: RecordableHistogram): void {
  const duration = now() - start;
  if (histogram !== undefined)
    histogram.record(MathCeil(duration * 1e6));
  const entry =
    createPerformanceNodeEntry(
      name,
      'function',
      start,
      duration,
      args);

  for (let n = 0; n < args.length; n++)
    entry[n] = args[n];

  enqueue(entry);
}

function timerify<A extends unknown[], R>(
  fn: (...args: A) => R,
  options: { histogram?: RecordableHistogram } = kEmptyObject,
): (...args: A) => R {
  validateFunction(fn, 'fn');

  validateObject(options, 'options');
  const {
    histogram,
  } = options;

  if (histogram !== undefined &&
      (!isHistogram(histogram) || typeof (histogram as RecordableHistogram).record !== 'function')) {
    throw new ERR_INVALID_ARG_TYPE(
      'options.histogram',
      'RecordableHistogram',
      histogram);
  }

  function timerified(this: unknown, ...args: A): R {
    const isConstructorCall = new.target !== undefined;
    const start = now();
    const result = isConstructorCall ?
      ReflectConstruct(fn, args, fn) :
      ReflectApply(fn, this, args);
    if (!isConstructorCall && typeof (result as Finally<R> | null | undefined)?.finally === 'function') {
      return (result as Finally<R>).finally(
        FunctionPrototypeBind(
          processComplete,
          result,
          fn.name,
          start,
          args,
          histogram));
    }
    processComplete(fn.name, start, args, histogram);
    return result;
  }

  ObjectDefineProperties(timerified, {
    length: {
      __proto__: null,
      configurable: false,
      enumerable: true,
      value: fn.length,
    },
    name: {
      __proto__: null,
      configurable: false,
      enumerable: true,
      value: `timerified ${fn.name}`,
    },
  });

  return timerified;
}

export default timerify;
