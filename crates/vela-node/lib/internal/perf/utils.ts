// Ported from Node.js v26.12.1, lib/internal/perf/utils.js (MIT: see
// crates/vela-node/LICENSE), the part the ported modules use: `now`. Node's comes from
// `internalBinding('performance')`: milliseconds since the time origin, when the process
// started. Vela's counts from where `process.uptime` does, the process's start.
// (`getMilestoneTimestamp` and `getTimeOriginTimestamp` wait for perf_hooks.)

import { uptime } from 'vela:node/process';

/** Milliseconds, with fractions, since the process started. */
function now(): number {
  return uptime() * 1000;
}

export default {
  now,
};
export {
  now,
};
