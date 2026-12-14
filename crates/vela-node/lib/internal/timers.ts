// Ported from Node.js v26.12.1, lib/internal/timers.js (MIT: see crates/vela-node/LICENSE).
// Constants shared with node:test and timers.

// Timeout values > TIMEOUT_MAX are set to 1.
const TIMEOUT_MAX = 2 ** 31 - 1;

export { TIMEOUT_MAX };
