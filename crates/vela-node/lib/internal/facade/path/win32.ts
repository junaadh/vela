// What an ES module may import from `node:path/win32` by name beyond its own exports: members it
// loads only when asked for (see `builtin_facade` in vela-front). Node's facade reads all.
import builtin from 'node:path/win32';

export * from 'node:path/win32';
export { default } from 'node:path/win32';
export const {
  _makeLong,
} = builtin;
