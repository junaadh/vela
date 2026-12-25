// Ported from Node.js v26.12.1, lib/internal/perf/nodetiming.js (MIT: see crates/vela-node/LICENSE).
// The code is Node's; Vela's changes are types, ES module imports and exports in place of
// `require` and `module.exports`, and what a `Vela:` comment says.

import { PerformanceEntry, type InspectOptions } from 'node:internal/perf/performance_entry';
import { now, getMilestoneTimestamp } from 'node:internal/perf/utils';
import { customInspectSymbol as kInspect } from 'node:internal/util';
import { inspect } from 'node:internal/util/inspect';
import {
  constants,
  loopIdleTime,
  uvMetricsInfo,
  uvMetricsBuffer,
  uvMetricsBigIntBuffer,
} from 'vela:node/performance_binding';

const {
  ObjectDefineProperties,
  ObjectSetPrototypeOf,
} = primordials;

const {
  NODE_PERFORMANCE_MILESTONE_NODE_START,
  NODE_PERFORMANCE_MILESTONE_V8_START,
  NODE_PERFORMANCE_MILESTONE_LOOP_START,
  NODE_PERFORMANCE_MILESTONE_LOOP_EXIT,
  NODE_PERFORMANCE_MILESTONE_BOOTSTRAP_COMPLETE,
  NODE_PERFORMANCE_MILESTONE_ENVIRONMENT,
} = constants;

class PerformanceNodeTiming {
  declare readonly name: string;
  declare readonly entryType: string;
  declare readonly startTime: number;
  declare readonly duration: number;
  declare readonly nodeStart: number;
  declare readonly v8Start: number;
  declare readonly environment: number;
  declare readonly loopStart: number;
  declare readonly loopExit: number;
  declare readonly bootstrapComplete: number;
  declare readonly idleTime: number;
  declare readonly uvMetricsInfo: { loopCount: number; events: number; eventsWaiting: number };
  declare readonly uvMetricsInfoBigInt: { loopCount: bigint; events: bigint; eventsWaiting: bigint };

  constructor() {
    ObjectDefineProperties(this, {
      name: {
        __proto__: null,
        enumerable: true,
        configurable: true,
        value: 'node',
      },

      entryType: {
        __proto__: null,
        enumerable: true,
        configurable: true,
        value: 'node',
      },

      startTime: {
        __proto__: null,
        enumerable: true,
        configurable: true,
        value: 0,
      },

      duration: {
        __proto__: null,
        enumerable: true,
        configurable: true,
        get: now,
      },

      nodeStart: {
        __proto__: null,
        enumerable: true,
        configurable: true,
        get(): number {
          return getMilestoneTimestamp(NODE_PERFORMANCE_MILESTONE_NODE_START);
        },
      },

      v8Start: {
        __proto__: null,
        enumerable: true,
        configurable: true,
        get(): number {
          return getMilestoneTimestamp(NODE_PERFORMANCE_MILESTONE_V8_START);
        },
      },

      environment: {
        __proto__: null,
        enumerable: true,
        configurable: true,
        get(): number {
          return getMilestoneTimestamp(NODE_PERFORMANCE_MILESTONE_ENVIRONMENT);
        },
      },

      loopStart: {
        __proto__: null,
        enumerable: true,
        configurable: true,
        get(): number {
          return getMilestoneTimestamp(NODE_PERFORMANCE_MILESTONE_LOOP_START);
        },
      },

      loopExit: {
        __proto__: null,
        enumerable: true,
        configurable: true,
        get(): number {
          return getMilestoneTimestamp(NODE_PERFORMANCE_MILESTONE_LOOP_EXIT);
        },
      },

      bootstrapComplete: {
        __proto__: null,
        enumerable: true,
        configurable: true,
        get(): number {
          return getMilestoneTimestamp(
            NODE_PERFORMANCE_MILESTONE_BOOTSTRAP_COMPLETE);
        },
      },

      idleTime: {
        __proto__: null,
        enumerable: true,
        configurable: true,
        get: loopIdleTime,
      },

      uvMetricsInfo: {
        __proto__: null,
        enumerable: true,
        configurable: true,
        get: () => {
          uvMetricsInfo();
          return {
            loopCount: uvMetricsBuffer[0],
            events: uvMetricsBuffer[1],
            eventsWaiting: uvMetricsBuffer[2],
          };
        },
      },

      // Not enumerable, so that copying the enumerable properties, e.g. with
      // `{ ...performance.nodeTiming }`, does not produce an object that
      // JSON.stringify() cannot serialize.
      uvMetricsInfoBigInt: {
        __proto__: null,
        enumerable: false,
        configurable: true,
        get: () => {
          uvMetricsInfo();
          return {
            loopCount: uvMetricsBigIntBuffer[0],
            events: uvMetricsBigIntBuffer[1],
            eventsWaiting: uvMetricsBigIntBuffer[2],
          };
        },
      },
    });
  }

  [kInspect](depth: number, options: InspectOptions): unknown {
    if (depth < 0) return this;

    const opts = {
      ...options,
      depth: options.depth == null ? null : options.depth - 1,
    };

    return `PerformanceNodeTiming ${inspect(this.toJSON(), opts)}`;
  }

  toJSON(): object {
    // uvMetricsInfoBigInt is intentionally omitted: JSON.stringify() cannot
    // serialize bigint values.
    return {
      name: 'node',
      entryType: 'node',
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

ObjectSetPrototypeOf(
  PerformanceNodeTiming.prototype,
  PerformanceEntry.prototype);

export default new PerformanceNodeTiming();
