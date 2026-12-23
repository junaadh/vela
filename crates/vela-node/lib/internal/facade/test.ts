// What an ES module may import from `node:test` by name beyond its own exports: members it
// loads only when asked for (see `builtin_facade` in vela-front). Node's facade reads all.
import builtin from 'node:test';

export * from 'node:test';
export { default } from 'node:test';
export const {
  expectFailure,
  only,
  skip,
  todo,
} = builtin;
