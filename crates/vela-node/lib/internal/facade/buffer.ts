// What an ES module may import from `node:buffer` by name beyond its own exports: members it
// loads only when asked for (see `builtin_facade` in vela-front). Node's facade reads all.
import builtin from 'node:buffer';

export * from 'node:buffer';
export { default } from 'node:buffer';
export const {
  INSPECT_MAX_BYTES,
} = builtin;
