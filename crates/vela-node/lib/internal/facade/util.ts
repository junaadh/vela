// What an ES module may import from `node:util` by name beyond its own exports: members it
// loads only when asked for (see `builtin_facade` in vela-front). Node's facade reads all.
// Not `setTraceSigInt`, which Vela has not ported yet.
import builtin from 'node:util';

export * from 'node:util';
export { default } from 'node:util';
export const {
  MIMEParams,
  MIMEType,
  aborted,
  debounce,
  diff,
  throttle,
  transferableAbortController,
  transferableAbortSignal,
} = builtin;
