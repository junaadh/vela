// What an ES module may import from `node:module` by name beyond its own exports: members it
// loads only when asked for (see `builtin_facade` in vela-front). Node's facade reads all.
import builtin from 'node:module';

export * from 'node:module';
export { default } from 'node:module';
export const {
  _cache,
  _extensions,
  _initPaths,
  _load,
  _nodeModulePaths,
  _resolveFilename,
  _resolveLookupPaths,
  globalPaths,
} = builtin;
