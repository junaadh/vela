// Ported from Node.js v26.12.1, lib/internal/perf/event_loop_utilization.js (MIT: see crates/vela-node/LICENSE).
// Vela: takes how long the loop has run, not when it started: a worker's is on another
// process's clock.

import { loopIdleTime } from 'vela:node/performance_time';
import { loopTimes, uptime } from 'vela:node/process';

export interface EventLoopUtilization {
  idle: number;
  active: number;
  utilization: number;
}

/** `elapsed` and `loopIdleTime` are milliseconds since the loop started (-1: not yet) and those it slept. */
export function internalEventLoopUtilization(
  elapsed: number,
  loopIdleTime: number,
  util1?: EventLoopUtilization,
  util2?: EventLoopUtilization,
): EventLoopUtilization {
  if (elapsed < 0) {
    return { idle: 0, active: 0, utilization: 0 };
  }

  if (util1 && util2) {
    const idle = util1.idle - util2.idle;
    const active = util1.active - util2.active;
    return { idle, active, utilization: active / (idle + active) };
  }

  const active = elapsed - loopIdleTime;

  if (!util1) {
    return {
      idle: loopIdleTime,
      active,
      utilization: active / (loopIdleTime + active),
    };
  }

  const idleDelta = loopIdleTime - util1.idle;
  const activeDelta = active - util1.active;
  return {
    idle: idleDelta,
    active: activeDelta,
    utilization: activeDelta / (idleDelta + activeDelta),
  };
}

export function eventLoopUtilization(util1?: EventLoopUtilization, util2?: EventLoopUtilization): EventLoopUtilization {
  const started = loopTimes()[0];
  return internalEventLoopUtilization(started < 0 ? -1 : uptime() * 1e3 - started, loopIdleTime(), util1, util2);
}
