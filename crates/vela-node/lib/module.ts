// Vela's `node:module`: the public parts of Node.js v26.12.1's lib/module.js and
// lib/internal/modules/cjs/loader.js (MIT: see crates/vela-node/LICENSE) that a program
// without Node's loader can have: `builtinModules`, `isBuiltin` and `createRequire`.
//
// Vela resolves `require` when it compiles, so `createRequire` is the compiler's: in an
// ES module, `const require = createRequire(import.meta.url)` gives a `require` that
// loads what it is seen called with (`require('./x')`, `require.resolve('./x')`, string
// literals). The function below is what a program gets when it uses `createRequire` some
// other way (passes it on, calls it from CommonJS): its `require` cannot load anything.

import { codes } from 'node:internal/errors';
import { validateString } from 'node:internal/validators';

const {
  ObjectDefineProperty,
  ObjectFreeze,
  ReflectGet,
  SafeSet,
  StringPrototypeSlice,
  StringPrototypeStartsWith,
} = primordials;

const { ERR_INVALID_ARG_VALUE } = codes;

// Node's public built-in ids (BuiltinModule's `builtinIds` less `internal/*` and the
// ones behind an --experimental flag), sorted as Node lists them.
const publicBuiltinIds: string[] = [
  '_http_agent', '_http_client', '_http_common', '_http_incoming', '_http_outgoing',
  '_http_server', '_stream_duplex', '_stream_passthrough', '_stream_readable',
  '_stream_transform', '_stream_wrap', '_stream_writable', '_tls_common', '_tls_wrap',
  'assert', 'assert/strict', 'async_hooks', 'buffer', 'child_process', 'cluster',
  'console', 'constants', 'crypto', 'dgram', 'diagnostics_channel', 'dns', 'dns/promises',
  'domain', 'events', 'fs', 'fs/promises', 'http', 'http2', 'https', 'inspector',
  'inspector/promises', 'module', 'net', 'os', 'path', 'path/posix', 'path/win32',
  'perf_hooks', 'process', 'punycode', 'querystring', 'readline', 'readline/promises',
  'repl', 'sea', 'stream', 'stream/consumers', 'stream/promises', 'stream/web',
  'string_decoder', 'sys', 'test', 'test/reporters', 'timers', 'timers/promises', 'tls',
  'trace_events', 'tty', 'url', 'util', 'util/types', 'v8', 'vm', 'wasi', 'worker_threads',
  'zlib',
];

// The ones only `node:` names (realm.js's `schemelessBlockList`, less those behind a flag).
const schemeOnlyIds = new SafeSet(['sea', 'test', 'test/reporters']);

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

/** A `require` function as `createRequire` gives it. */
interface RequireFunction {
  (id: string): never;
  resolve: (request: string) => never;
}

const createRequireError = 'must be a file URL object, file URL string, ' +
  'or absolute path string';

// What a `require` the compiler could not see does: Vela cannot load a module it did
// not compile.
function notSeen(id: string): never {
  validateString(id, 'id');
  const error = new Error(`Cannot find module '${id}': Vela resolves require() when it ` +
    'compiles, and this require() comes from a createRequire() it did not see. Call ' +
    'createRequire() in an ES module and the function it returns, through the variable ' +
    "it was assigned to, with a string literal: const require = createRequire(import.meta.url); require('./x').");
  ObjectDefineProperty(error, 'code', { __proto__: null, value: 'MODULE_NOT_FOUND', writable: true, enumerable: true, configurable: true });
  throw error;
}

function isURL(value: unknown): value is { href: string; protocol: string } {
  return value !== null && typeof value === 'object' &&
    typeof ReflectGet(value, 'href') === 'string' && typeof ReflectGet(value, 'protocol') === 'string';
}

function createRequire(filename: unknown): RequireFunction {
  // Node's validation: a file URL (object or string) or an absolute path.
  const valid = isURL(filename) ?
    filename.protocol === 'file:' :
    typeof filename === 'string' &&
      (StringPrototypeStartsWith(filename, '/') || StringPrototypeStartsWith(filename, 'file:'));
  if (!valid) {
    throw new ERR_INVALID_ARG_VALUE('filename', filename, createRequireError);
  }
  const require = function require(id: string): never {
    return notSeen(id);
  };
  require.resolve = function resolve(request: string): never {
    return notSeen(request);
  };
  return require;
}

// Node's `Module` (the CommonJS loader class) as far as a program sees it here: its
// static members.
function Module(): void {}
Module.builtinModules = builtinModules;
Module.isBuiltin = isBuiltin;
Module.createRequire = createRequire;
Module.Module = Module;

// Vela: Node's ES module facade for a built-in, written out: `module.exports` as the
// default and `"module.exports"` export, and each of its properties by name.
export default Module;
export { Module as 'module.exports', Module, builtinModules, isBuiltin, createRequire };
