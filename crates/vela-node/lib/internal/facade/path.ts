// What an ES module may import from `node:path` by name beyond its own exports: members it
// loads only when asked for (see `builtin_facade` in vela-front). Node's facade reads all.
import builtin from 'node:path';

export * from 'node:path';
export { default } from 'node:path';
export const {
  _makeLong,
} = builtin;
