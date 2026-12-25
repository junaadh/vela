// Ported from Node.js v26.12.1, src/node_perf.cc (MIT: see crates/vela-node/LICENSE): the part of
// `internalBinding('performance')` that tells times, a module of its own as every event has one.

import { told } from 'node:internal/channel';
import { milestone, startedAt } from 'vela:node/performance';
import { loopTimes, uptime } from 'vela:node/process';

const { MathRound, Number, ObjectDefineProperty, StringPrototypeStartsWith } = primordials;

const constants = {
  NODE_PERFORMANCE_GC_MAJOR: 4,
  NODE_PERFORMANCE_GC_MINOR: 1,
  NODE_PERFORMANCE_GC_MINOR_MARK_SWEEP: 2,
  NODE_PERFORMANCE_GC_INCREMENTAL: 8,
  NODE_PERFORMANCE_GC_WEAKCB: 16,
  NODE_PERFORMANCE_GC_FLAGS_NO: 0,
  NODE_PERFORMANCE_GC_FLAGS_CONSTRUCT_RETAINED: 2,
  NODE_PERFORMANCE_GC_FLAGS_FORCED: 4,
  NODE_PERFORMANCE_GC_FLAGS_SYNCHRONOUS_PHANTOM_PROCESSING: 8,
  NODE_PERFORMANCE_GC_FLAGS_ALL_AVAILABLE_GARBAGE: 16,
  NODE_PERFORMANCE_GC_FLAGS_ALL_EXTERNAL_MEMORY: 32,
  NODE_PERFORMANCE_GC_FLAGS_SCHEDULE_IDLE: 64,
  NODE_PERFORMANCE_ENTRY_TYPE_GC: 0,
  NODE_PERFORMANCE_ENTRY_TYPE_HTTP: 1,
  NODE_PERFORMANCE_ENTRY_TYPE_HTTP2: 2,
  NODE_PERFORMANCE_ENTRY_TYPE_NET: 3,
  NODE_PERFORMANCE_ENTRY_TYPE_DNS: 4,
  NODE_PERFORMANCE_ENTRY_TYPE_QUIC: 5,
  NODE_PERFORMANCE_MILESTONE_TIME_ORIGIN_TIMESTAMP: 0,
  NODE_PERFORMANCE_MILESTONE_TIME_ORIGIN: 1,
  NODE_PERFORMANCE_MILESTONE_ENVIRONMENT: 2,
  NODE_PERFORMANCE_MILESTONE_NODE_START: 3,
  NODE_PERFORMANCE_MILESTONE_V8_START: 4,
  NODE_PERFORMANCE_MILESTONE_LOOP_START: 5,
  NODE_PERFORMANCE_MILESTONE_LOOP_EXIT: 6,
  NODE_PERFORMANCE_MILESTONE_BOOTSTRAP_COMPLETE: 7,
} as const;

// NODE_DEFINE_CONSTANT, and NODE_DEFINE_HIDDEN_CONSTANT for those of the library alone.
for (const name in constants) {
  ObjectDefineProperty(constants, name, {
    __proto__: null,
    writable: false,
    enumerable: StringPrototypeStartsWith(name, 'NODE_PERFORMANCE_GC_'),
    configurable: false,
  });
}

let origin: number | undefined;

/** Nanoseconds from this process's start to the time origin: a worker's is that of the program that made it. */
function timeOrigin(): number {
  return origin ??= told.__VELA_TIME_ORIGIN === undefined ? 0 : (MathRound(Number(told.__VELA_TIME_ORIGIN) * 1e3) - startedAt()) * 1e3;
}

/** The milestones as Node's array has them, by their constants. */
const milestones = {
  /** Microseconds since 1970. */
  get 0(): number { return startedAt() + timeOrigin() / 1e3; },
  /** Nanoseconds, these and those that follow, from this process's start. */
  get 1(): number { return timeOrigin(); },
  get 2(): number { return milestone(2); },
  get 3(): number { return milestone(0); },
  get 4(): number { return milestone(1); },
  get 5(): number { return milestone(4); },
  get 6(): number { return milestone(5); },
  get 7(): number { return milestone(3); },
};

/** Milliseconds, with fractions, since the time origin. */
function now(): number {
  return uptime() * 1e3 - timeOrigin() / 1e6;
}

function loopIdleTime(): number {
  return loopTimes()[2];
}

export { constants, loopIdleTime, milestones, now, timeOrigin };
