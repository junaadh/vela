// Ported from Node.js v26.12.1, lib/internal/perf/observe.js (MIT: see crates/vela-node/LICENSE), the
// part that what is observed uses: `net`, `http` and `dns` ask whether anyone observes before
// they measure. The observers themselves are in node:perf_hooks, which tells this module of them.

import { now } from 'node:internal/perf/utils';

const { ObjectCreate } = primordials;

/** What was measured, from `startPerf` to `stopPerf`. */
interface PerfContext {
  type: string;
  name: string;
  detail?: object;
  startTime?: number;
}

type Enqueue = (name: string, type: string, start: number, duration: number, detail: object) => void;

const observerCounts: Record<string, number | undefined> = ObjectCreate(null);
let enqueueNodeEntry: Enqueue | undefined;

/** `by` more observers want entries of `type`. */
function countObservers(type: string, by: number, enqueue: Enqueue): void {
  enqueueNodeEntry = enqueue;
  observerCounts[type] = (observerCounts[type] ?? 0) + by;
}

function hasObserver(type: string): boolean {
  return (observerCounts[type] ?? 0) > 0;
}

function startPerf<Key extends symbol>(target: { [K in Key]?: PerfContext }, key: Key, context: PerfContext): void {
  target[key] = { ...context, startTime: now() };
}

function stopPerf<Key extends symbol>(
  target: { [K in Key]?: PerfContext },
  key: Key,
  context: { detail?: object } = {},
): void {
  const ctx = target[key];
  if (!ctx) {
    return;
  }
  const startTime = ctx.startTime ?? 0;
  enqueueNodeEntry?.(ctx.name, ctx.type, startTime, now() - startTime, { ...ctx.detail, ...context.detail });
}

export { countObservers, hasObserver, startPerf, stopPerf };
export type { PerfContext };
