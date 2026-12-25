// Ported from Node.js v26.12.1, lib/internal/perf/performance.js (MIT: see crates/vela-node/LICENSE).
// The code is Node's; Vela's changes are types, ES module imports and exports in place of
// `require` and `module.exports`, and what a `Vela:` comment says.

import { codes } from 'node:internal/errors';
import {
  EventTarget,
  Event,
  kTrustEvent,
  initEventTarget,
  defineEventHandler,
} from 'node:internal/event_target';
import { now, getTimeOriginTimestamp } from 'node:internal/perf/utils';
import { markResourceTiming } from 'node:internal/perf/resource_timing';
import {
  mark,
  measure,
  clearMarkTimings,
  type MarkOptions,
  type MeasureStart,
  type PerformanceMark,
  type PerformanceMeasure,
} from 'node:internal/perf/usertiming';
import {
  clearEntriesFromBuffer,
  filterBufferMapByNameAndType,
  setResourceTimingBufferSize,
  setDispatchBufferFull,
} from 'node:internal/perf/observe';
import { eventLoopUtilization } from 'node:internal/perf/event_loop_utilization';
import nodeTiming from 'node:internal/perf/nodetiming';
import timerify from 'node:internal/perf/timerify';
import type { InspectOptions, PerformanceEntry } from 'node:internal/perf/performance_entry';
import { customInspectSymbol as kInspect, kEnumerableProperty, kEmptyObject } from 'node:internal/util';
import { inspect } from 'node:internal/util/inspect';
import { validateThisInternalField } from 'node:internal/validators';
import { converters } from 'node:internal/webidl';

const {
  ObjectDefineProperties,
  ReflectConstruct,
  Symbol,
  SymbolToStringTag,
} = primordials;

const {
  ERR_ILLEGAL_CONSTRUCTOR,
  ERR_MISSING_ARGS,
} = codes;

const kPerformanceBrand: unique symbol = Symbol('performance') as typeof kPerformanceBrand;

class Performance extends EventTarget {
  declare [kPerformanceBrand]: boolean;
  declare eventLoopUtilization: typeof eventLoopUtilization;
  declare nodeTiming: typeof nodeTiming;
  declare markResourceTiming: typeof markResourceTiming;
  declare timerify: typeof timerify;
  declare onresourcetimingbufferfull: ((event: Event) => void) | null;

  constructor() {
    super();
    throw new ERR_ILLEGAL_CONSTRUCTOR();
  }

  [kInspect](depth: number, options: InspectOptions): unknown {
    if (depth < 0) return this;

    const opts = {
      ...options,
      depth: options.depth == null ? null : options.depth - 1,
    };

    return `Performance ${inspect({
      nodeTiming: this.nodeTiming,
      timeOrigin: this.timeOrigin,
    }, opts)}`;
  }

  clearMarks(name: string | undefined = undefined): void {
    validateThisInternalField(this, kPerformanceBrand, 'Performance');
    if (name !== undefined) {
      name = `${name}`;
    }
    clearMarkTimings(name);
    clearEntriesFromBuffer('mark', name);
  }

  clearMeasures(name: string | undefined = undefined): void {
    validateThisInternalField(this, kPerformanceBrand, 'Performance');
    if (name !== undefined) {
      name = `${name}`;
    }
    clearEntriesFromBuffer('measure', name);
  }

  clearResourceTimings(name: string | undefined = undefined): void {
    validateThisInternalField(this, kPerformanceBrand, 'Performance');
    if (name !== undefined) {
      name = `${name}`;
    }
    clearEntriesFromBuffer('resource', name);
  }

  getEntries(): PerformanceEntry[] {
    validateThisInternalField(this, kPerformanceBrand, 'Performance');
    return filterBufferMapByNameAndType();
  }

  getEntriesByName(name: string, type: string | undefined = undefined): PerformanceEntry[] {
    validateThisInternalField(this, kPerformanceBrand, 'Performance');
    if (arguments.length === 0) {
      throw new ERR_MISSING_ARGS('name');
    }
    name = `${name}`;
    if (type !== undefined) {
      type = `${type}`;
    }
    return filterBufferMapByNameAndType(name, type);
  }

  getEntriesByType(type: string): PerformanceEntry[] {
    validateThisInternalField(this, kPerformanceBrand, 'Performance');
    if (arguments.length === 0) {
      throw new ERR_MISSING_ARGS('type');
    }
    type = `${type}`;
    return filterBufferMapByNameAndType(undefined, type);
  }

  mark(name: string, options: MarkOptions = kEmptyObject): PerformanceMark {
    validateThisInternalField(this, kPerformanceBrand, 'Performance');
    if (arguments.length === 0) {
      throw new ERR_MISSING_ARGS('name');
    }
    return mark(name, options);
  }

  measure(
    name: string,
    startOrMeasureOptions: MeasureStart = kEmptyObject,
    endMark: string | undefined = undefined,
  ): PerformanceMeasure {
    validateThisInternalField(this, kPerformanceBrand, 'Performance');
    if (arguments.length === 0) {
      throw new ERR_MISSING_ARGS('name');
    }
    return measure(name, startOrMeasureOptions, endMark);
  }

  now(): number {
    validateThisInternalField(this, kPerformanceBrand, 'Performance');
    return now();
  }

  setResourceTimingBufferSize(maxSize: number): void {
    validateThisInternalField(this, kPerformanceBrand, 'Performance');
    if (arguments.length === 0) {
      throw new ERR_MISSING_ARGS('maxSize');
    }
    maxSize = converters['unsigned long'](
      maxSize,
      { __proto__: null, context: 'maxSize' },
    );
    return setResourceTimingBufferSize(maxSize);
  }

  get timeOrigin(): number {
    validateThisInternalField(this, kPerformanceBrand, 'Performance');
    return getTimeOriginTimestamp();
  }

  toJSON(): object {
    validateThisInternalField(this, kPerformanceBrand, 'Performance');
    return {
      nodeTiming: this.nodeTiming,
      timeOrigin: this.timeOrigin,
      eventLoopUtilization: this.eventLoopUtilization(),
    };
  }
}

ObjectDefineProperties(Performance.prototype, {
  clearMarks: kEnumerableProperty,
  clearMeasures: kEnumerableProperty,
  clearResourceTimings: kEnumerableProperty,
  getEntries: kEnumerableProperty,
  getEntriesByName: kEnumerableProperty,
  getEntriesByType: kEnumerableProperty,
  mark: kEnumerableProperty,
  measure: kEnumerableProperty,
  now: kEnumerableProperty,
  timeOrigin: kEnumerableProperty,
  toJSON: kEnumerableProperty,
  setResourceTimingBufferSize: kEnumerableProperty,
  [SymbolToStringTag]: {
    __proto__: null,
    writable: false,
    enumerable: false,
    configurable: true,
    value: 'Performance',
  },

  // Node.js specific extensions.
  eventLoopUtilization: {
    __proto__: null,
    configurable: true,
    // Node.js specific extensions.
    enumerable: false,
    writable: true,
    value: eventLoopUtilization,
  },
  nodeTiming: {
    __proto__: null,
    configurable: true,
    // Node.js specific extensions.
    enumerable: false,
    writable: true,
    value: nodeTiming,
  },
  // In the browser, this function is not public.  However, it must be used inside fetch
  // which is a Node.js dependency, not a internal module
  markResourceTiming: {
    __proto__: null,
    configurable: true,
    // Node.js specific extensions.
    enumerable: false,
    writable: true,
    value: markResourceTiming,
  },
  timerify: {
    __proto__: null,
    configurable: true,
    // Node.js specific extensions.
    enumerable: false,
    writable: true,
    value: timerify,
  },
});
defineEventHandler(Performance.prototype, 'resourcetimingbufferfull');

function createPerformance(): Performance {
  return ReflectConstruct(function Performance(this: Performance) {
    initEventTarget(this);
    this[kPerformanceBrand] = true;
  }, [], Performance);
}

const performance = createPerformance();

function dispatchBufferFull(type: string): void {
  const event = new Event(type, {
    [kTrustEvent]: true,
  });
  performance.dispatchEvent(event);
}
setDispatchBufferFull(dispatchBufferFull);

export {
  Performance,
  performance,
};
