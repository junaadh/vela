// What an ES module may import from `node:v8` by name beyond its own exports: members it
// loads only when asked for (see `builtin_facade` in vela-front). Node's facade reads all.
import builtin from 'node:v8';

export * from 'node:v8';
export { default } from 'node:v8';
export const {
  promiseHooks,
} = builtin;
