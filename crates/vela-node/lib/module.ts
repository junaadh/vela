// Vela's `node:module`: the public parts of Node.js v26.12.1's lib/module.js (MIT: see
// crates/vela-node/LICENSE), on the loader every CommonJS module of the program shares.
// Where the compiler sees `createRequire(import.meta.url)` it links what the result is
// called with; any other use finds modules when it runs.

import { createRequire as createRequireAt, Module, runFile, type Require } from 'node:internal/modules/cjs/loader';
import { BuiltinModule } from 'node:internal/bootstrap/realm';

const {
  ObjectAssign,
  ObjectFreeze,
  SafeSet,
  StringPrototypeSlice,
  StringPrototypeStartsWith,
} = primordials;

// Node's public built-in ids (BuiltinModule's `builtinIds` less `internal/*` and the
// ones behind an --experimental flag that was not given), sorted as Node lists them.
const publicBuiltinIds: string[] = [
  '_http_agent', '_http_client', '_http_common', '_http_incoming', '_http_outgoing',
  '_http_server', '_stream_duplex', '_stream_passthrough', '_stream_readable',
  '_stream_transform', '_stream_wrap', '_stream_writable', '_tls_common', '_tls_wrap',
  'assert', 'assert/strict', 'async_hooks', 'bench', 'bench/reporters', 'buffer', 'child_process', 'cluster',
  'console', 'constants', 'crypto', 'dgram', 'diagnostics_channel', 'dns', 'dns/promises',
  'domain', 'events', 'fs', 'fs/promises', 'http', 'http2', 'https', 'inspector',
  'inspector/promises', 'module', 'net', 'os', 'path', 'path/posix', 'path/win32',
  'perf_hooks', 'process', 'punycode', 'querystring', 'readline', 'readline/promises',
  'repl', 'sea', 'sqlite', 'stream', 'stream/consumers', 'stream/iter', 'stream/promises', 'stream/web',
  'string_decoder', 'sys', 'test', 'test/reporters', 'timers', 'timers/promises', 'tls',
  'trace_events', 'tty', 'url', 'util', 'util/types', 'v8', 'vfs', 'vm', 'wasi', 'worker_threads',
  'zlib', 'zlib/iter',
].filter((id) => !BuiltinModule.isWithheld(id));

// The ones only `node:` names (realm.js's `schemelessBlockList`, less those behind a flag).
const schemeOnlyIds = new SafeSet(['bench', 'bench/reporters', 'sea', 'sqlite', 'test', 'test/reporters', 'vfs']);

const canBeRequiredByUsersList = new SafeSet(publicBuiltinIds);
const canBeRequiredByUsersWithoutSchemeList = new SafeSet(
  publicBuiltinIds.filter((id) => !schemeOnlyIds.has(id)));

function isBuiltin(id: string): boolean {
  return canBeRequiredByUsersWithoutSchemeList.has(id) || (
    typeof id === 'string' &&
      StringPrototypeStartsWith(id, 'node:') &&
      canBeRequiredByUsersList.has(StringPrototypeSlice(id, 5))
  );
}

// BuiltinModule.getAllBuiltinModuleIds(): the schemeless ones, then `node:` + the rest.
const builtinModules: readonly string[] = ObjectFreeze([
  ...publicBuiltinIds.filter((id) => !schemeOnlyIds.has(id)),
  ...publicBuiltinIds.filter((id) => schemeOnlyIds.has(id)).map((id) => 'node:' + id),
]);

function createRequire(filename: unknown): Require {
  return createRequireAt(filename);
}

import { syncBuiltinESMExports } from 'node:internal/modules/builtin_exports';
import { constants, enableCompileCache, flushCompileCache, getCompileCacheDir } from 'node:internal/modules/compile_cache';
import type { ModuleHooks } from 'node:internal/modules/customization_hooks';
import type { RegisterOptions } from 'node:internal/modules/esm/hooked_loader';
import { kEmptyObject } from 'node:internal/util';
import type { StripOptions } from 'node:internal/modules/typescript';
import { SourceMap } from 'node:internal/source_map/source_map';
import { findSourceMap, getSourceMapsSupport, setSourceMapsSupport } from 'node:internal/source_map/source_map_cache';

/** Its module is read by the programs that call it: hooks are rare. */
function registerHooks(hooks: Parameters<typeof import('node:internal/modules/customization_hooks').registerHooks>[0]): ModuleHooks {
  const { registerHooks: register } = require('node:internal/modules/customization_hooks') as typeof import('node:internal/modules/customization_hooks');
  return register(hooks);
}

function register(specifier: string | URL, parentURL: string | URL | RegisterOptions | undefined = undefined, options?: RegisterOptions): void {
  const { register: start } = require('node:internal/modules/esm/hooked_loader') as typeof import('node:internal/modules/esm/hooked_loader');
  start(specifier, parentURL, options);
}

function findPackageJSON(specifier: string | URL, base: string | URL = 'data:'): string | undefined {
  const { findPackageJSON: find } = require('node:internal/modules/package_json_reader') as typeof import('node:internal/modules/package_json_reader');
  return arguments.length === 0 ? (find as () => string | undefined)() : find(specifier, base);
}

function stripTypeScriptTypes(code: string, options: StripOptions = kEmptyObject): string {
  const { stripTypeScriptTypes: strip } = require('node:internal/modules/typescript') as typeof import('node:internal/modules/typescript');
  return strip(code, options);
}

function runMain(main = process.argv[1]): void {
  runFile(main);
}

const NodeModule = ObjectAssign(Module, { builtinModules, isBuiltin, createRequire, constants, enableCompileCache, flushCompileCache, getCompileCacheDir, SourceMap, getSourceMapsSupport, setSourceMapsSupport, findSourceMap, register, registerHooks, runMain, findPackageJSON, stripTypeScriptTypes, syncBuiltinESMExports, Module });

// Vela: Node's ES module facade for a built-in, written out: `module.exports` as the
// default and `"module.exports"` export, and each of its properties by name.
export default NodeModule;
export { NodeModule as 'module.exports', NodeModule as Module, builtinModules, isBuiltin, createRequire, constants, enableCompileCache, flushCompileCache, getCompileCacheDir, SourceMap, getSourceMapsSupport, setSourceMapsSupport, findSourceMap, register, registerHooks, runMain, findPackageJSON, stripTypeScriptTypes, syncBuiltinESMExports };
