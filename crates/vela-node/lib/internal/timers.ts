// Ported from Node.js v26.12.1, lib/internal/timers.js (MIT: see crates/vela-node/LICENSE).
// Constants shared with node:test and timers. `setUnrefTimeout` is the unref'd timer
// Node's internal tests schedule.

import { validateFunction } from 'node:internal/validators';

// Timeout values > TIMEOUT_MAX are set to 1.
const TIMEOUT_MAX = 2 ** 31 - 1;

function setUnrefTimeout(callback: (...args: unknown[]) => void, after?: number, ...args: unknown[]): VelaTimeout {
  validateFunction(callback, 'callback');
  const timer = setTimeout(callback, after, ...args);
  timer.unref();
  return timer;
}

export { TIMEOUT_MAX, setUnrefTimeout };
