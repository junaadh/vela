// What an ES module may import from `node:events` by name beyond its own exports: members it
// loads only when asked for (see `builtin_facade` in vela-front). Node's facade reads all.
import builtin from 'node:events';

export * from 'node:events';
export { default } from 'node:events';
export const {
  EventEmitterAsyncResource,
} = builtin;
