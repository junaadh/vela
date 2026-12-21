// Ported from Node.js v26.12.1, lib/internal/modules/esm/get_format.js (MIT: see crates/vela-node/LICENSE).
// The REPL completer reads the extension map. Type stripping is on by default, as in Node 26.

export const extensionFormatMap: { [extension: string]: string } = {
  __proto__: null,
  '.cjs': 'commonjs',
  '.js': 'module',
  '.json': 'json',
  '.mjs': 'module',
  '.wasm': 'wasm',
  '.ts': 'module-typescript',
  '.mts': 'module-typescript',
  '.cts': 'commonjs-typescript',
};
