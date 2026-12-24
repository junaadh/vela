// Ported from Node.js v26.12.1, lib/cluster.js (MIT: see crates/vela-node/LICENSE).
// The code is Node's; Vela's changes are types, ES module imports and exports in place of
// `require` and `module.exports`, and what a `Vela:` comment says.

import type { ClusterChild } from 'node:internal/cluster/child';
import type { ClusterPrimary } from 'node:internal/cluster/primary';

const {
  ObjectPrototypeHasOwnProperty: ObjectHasOwn,
} = primordials;

/** What either side has: the other's members are missing. */
type Cluster = (ClusterPrimary & Partial<Omit<ClusterChild, keyof ClusterPrimary>>) |
  (ClusterChild & Partial<Omit<ClusterPrimary, keyof ClusterChild>>);

const cluster: Cluster = ObjectHasOwn(process.env, 'NODE_UNIQUE_ID') ?
  (require('node:internal/cluster/child') as typeof import('node:internal/cluster/child')).default :
  (require('node:internal/cluster/primary') as typeof import('node:internal/cluster/primary')).default;

export default cluster;
export { cluster as 'module.exports' };
export const {
  SCHED_NONE,
  SCHED_RR,
  Worker,
  _getServer,
  _setupWorker,
  disconnect,
  fork,
  isMaster,
  isPrimary,
  isWorker,
  schedulingPolicy,
  settings,
  setupMaster,
  setupPrimary,
  worker,
  workers,
} = cluster;
export type { Cluster };
