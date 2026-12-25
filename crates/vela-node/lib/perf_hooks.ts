// Ported from Node.js v26.12.1, lib/perf_hooks.js (MIT: see crates/vela-node/LICENSE).
// The code is Node's; Vela's changes are types, ES module imports and exports in place of
// `require` and `module.exports`, and what a `Vela:` comment says.

import { constants } from 'vela:node/performance_time';
import { PerformanceEntry } from 'node:internal/perf/performance_entry';
import { PerformanceResourceTiming } from 'node:internal/perf/resource_timing';
import { PerformanceObserver, PerformanceObserverEntryList } from 'node:internal/perf/observe';
import { PerformanceMark, PerformanceMeasure } from 'node:internal/perf/usertiming';
import { Performance, performance } from 'node:internal/perf/performance';
import { createHistogram, createSlidingWindowHistogram, importHistogram } from 'node:internal/histogram';
import monitorEventLoopDelay from 'node:internal/perf/event_loop_delay';
import { eventLoopUtilization } from 'node:internal/perf/event_loop_utilization';
import timerify from 'node:internal/perf/timerify';

const { ObjectDefineProperty } = primordials;

const perfHooks = {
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
  importHistogram,
  performance,
} as {
  Performance: typeof Performance;
  PerformanceEntry: typeof PerformanceEntry;
  PerformanceMark: typeof PerformanceMark;
  PerformanceMeasure: typeof PerformanceMeasure;
  PerformanceObserver: typeof PerformanceObserver;
  PerformanceObserverEntryList: typeof PerformanceObserverEntryList;
  PerformanceResourceTiming: typeof PerformanceResourceTiming;
  monitorEventLoopDelay: typeof monitorEventLoopDelay;
  eventLoopUtilization: typeof eventLoopUtilization;
  timerify: typeof timerify;
  createHistogram: typeof createHistogram;
  createSlidingWindowHistogram: typeof createSlidingWindowHistogram;
  importHistogram: typeof importHistogram;
  performance: typeof performance;
  readonly constants: typeof constants;
};

ObjectDefineProperty(perfHooks, 'constants', {
  __proto__: null,
  configurable: false,
  enumerable: true,
  value: constants,
});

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
  importHistogram,
  performance,
  constants,
};
export { perfHooks as 'module.exports' };
export default perfHooks;
