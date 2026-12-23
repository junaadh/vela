// What an ES module may import from `node:inspector` by name beyond its own exports: members it
// loads only when asked for (see `builtin_facade` in vela-front). Node's facade reads all.
import builtin from 'node:inspector';

export * from 'node:inspector';
export { default } from 'node:inspector';
export const {
  console,
} = builtin;
