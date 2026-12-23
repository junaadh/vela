// What an ES module may import from `node:inspector/promises` by name beyond its own exports: members it
// loads only when asked for (see `builtin_facade` in vela-front). Node's facade reads all.
import builtin from 'node:inspector/promises';

export * from 'node:inspector/promises';
export { default } from 'node:inspector/promises';
export const {
  console,
} = builtin;
