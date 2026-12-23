// What an ES module may import from `node:cluster` by name beyond its own exports: members it
// loads only when asked for (see `builtin_facade` in vela-front). Node's facade reads all.
import builtin from 'node:cluster';

export * from 'node:cluster';
export { default } from 'node:cluster';
export const {
  _events,
  _eventsCount,
  _maxListeners,
} = builtin;
