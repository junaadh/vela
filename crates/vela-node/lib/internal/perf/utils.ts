// Ported from Node.js v26.12.1, lib/internal/perf/utils.js (MIT: see crates/vela-node/LICENSE).
// The code is Node's; Vela's changes are types, ES module imports and exports in place of
// `require` and `module.exports`, and what a `Vela:` comment says.

import { constants, milestones, now } from 'vela:node/performance_time';

const {
  NODE_PERFORMANCE_MILESTONE_TIME_ORIGIN,
  NODE_PERFORMANCE_MILESTONE_TIME_ORIGIN_TIMESTAMP,
} = constants;

function getTimeOrigin(): number {
  return milestones[NODE_PERFORMANCE_MILESTONE_TIME_ORIGIN] / 1e6;
}

// Returns the milestone relative to the process start time in milliseconds.
function getMilestoneTimestamp(milestoneIdx: keyof typeof milestones): number {
  const ns = milestones[milestoneIdx];
  if (ns === -1)
    return ns;
  return ns / 1e6 - getTimeOrigin();
}

function getTimeOriginTimestamp(): number {
  return milestones[NODE_PERFORMANCE_MILESTONE_TIME_ORIGIN_TIMESTAMP] / 1e3;
}

export {
  now,
  getMilestoneTimestamp,
  getTimeOriginTimestamp,
};
