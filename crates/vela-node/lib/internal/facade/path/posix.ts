// What an ES module may import from `node:path/posix` by name beyond its own exports: members it
// loads only when asked for (see `builtin_facade` in vela-front). Node's facade reads all.
import builtin from 'node:path/posix';

export * from 'node:path/posix';
export { default } from 'node:path/posix';
export const {
  _makeLong,
} = builtin;
