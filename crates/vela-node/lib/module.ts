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
  (id: string): unknown;
  resolve: ((request: string) => string) & { paths: (request: string) => string[] | null };
  cache: Record<string, unknown>;
  extensions: Record<string, unknown>;
}

const createRequireError = 'must be a file URL object, file URL string, ' +
  'or absolute path string';

function isURL(value: unknown): value is { href: string; protocol: string } {
  return value !== null && typeof value === 'object' &&
    typeof ReflectGet(value, 'href') === 'string' && typeof ReflectGet(value, 'protocol') === 'string';
}

function toFilename(filename: unknown): string {
  const raw = isURL(filename) ? filename.href : String(filename);
  if (StringPrototypeStartsWith(raw, 'file://')) {
    return decodeURIComponent(StringPrototypeSlice(raw, 7));
  }
  return raw;
}

function nodeModulePaths(from: string): string[] {
  const pathMod = process.getBuiltinModule('node:path') as {
    resolve: (p: string) => string;
    join: (...p: string[]) => string;
    dirname: (p: string) => string;
  };
  const paths: string[] = [];
  let cur = pathMod.resolve(from);
  while (true) {
    paths.push(pathMod.join(cur, 'node_modules'));
    const up = pathMod.dirname(cur);
    if (up === cur) break;
    cur = up;
  }
  return paths;
}

const sharedCache: Record<string, unknown> = Object.create(null);
const sharedExtensions: Record<string, unknown> = {
  '.js'(mod: { _compile: (content: string, filename: string) => void }, filename: string): void {
    const fs = process.getBuiltinModule('node:fs') as { readFileSync: (p: string, enc: string) => string };
    mod._compile(fs.readFileSync(filename, 'utf8'), filename);
  },
  '.json'(mod: { exports: unknown }, filename: string): void {
    const fs = process.getBuiltinModule('node:fs') as { readFileSync: (p: string, enc: string) => string };
    mod.exports = JSON.parse(fs.readFileSync(filename, 'utf8'));
  },
  '.node'(mod: { exports: unknown }, filename: string): void {
    (process as unknown as { dlopen: (m: { exports: unknown }, f: string) => void }).dlopen(mod, filename);
  },
};

function makeRuntimeRequire(filename: string, parent?: unknown): RequireFunction {
  const pathMod = process.getBuiltinModule('node:path') as { dirname: (p: string) => string };
  const dir = pathMod.dirname(filename);
  const parentObj = (parent && typeof parent === 'object' ? parent : { filename, path: dir, paths: nodeModulePaths(dir) }) as {
    filename?: string;
    path?: string;
    paths?: string[];
  };
  const dynReq = (globalThis as Record<string, unknown>).__velaDynamicRequire as
    | ((req: string, p: unknown, c: Record<string, unknown>, ro: boolean) => { value: unknown } | undefined)
    | undefined;

  const req = function require(id: string): unknown {
    validateString(id, 'id');
    const builtin = process.getBuiltinModule(id);
    if (builtin !== undefined) return builtin;
    if (typeof dynReq === 'function') {
      const hit = dynReq(id, parentObj, sharedCache, false);
      if (hit !== undefined) return hit.value;
    }
    const error = new Error(`Cannot find module '${id}'`);
    ObjectDefineProperty(error, 'code', { __proto__: null, value: 'MODULE_NOT_FOUND', writable: true, enumerable: true, configurable: true });
    throw error;
  } as RequireFunction;

  const resolve = function resolve(request: string): string {
    validateString(request, 'request');
    if (process.getBuiltinModule(request) !== undefined) return request;
    if (typeof dynReq === 'function') {
      const hit = dynReq(request, parentObj, sharedCache, true);
      if (hit !== undefined) return hit.value as string;
    }
    const error = new Error(`Cannot find module '${request}'`);
    ObjectDefineProperty(error, 'code', { __proto__: null, value: 'MODULE_NOT_FOUND', writable: true, enumerable: true, configurable: true });
    throw error;
  } as RequireFunction['resolve'];
  resolve.paths = function paths(_request: string): string[] | null {
    return nodeModulePaths(dir);
  };
  req.resolve = resolve;
  req.cache = sharedCache;
  req.extensions = sharedExtensions;
  return req;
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
  return makeRuntimeRequire(toFilename(filename));
}

// Node's `Module` (the CommonJS loader class).
class Module {
  id: string;
  path: string;
  exports: unknown;
  filename: string | null;
  loaded: boolean;
  children: unknown[];
  paths: string[];
  parent: unknown;

  static builtinModules = builtinModules;
  static isBuiltin = isBuiltin;
  static createRequire = createRequire;
  // Node's `module.findSourceMap`. With source maps off it is `undefined` for every
  // file, a non-string, and a `node:` builtin. The function has to exist: Next calls
  // it while printing a stack, and a missing function throws, which Next logs as
  // "Invalid source map" in place of the real frames.
  static findSourceMap(sourceURL: unknown): undefined {
    if (typeof sourceURL !== "string" || sourceURL.startsWith("node:")) {
      return undefined;
    }
    return undefined;
  }
  static Module: typeof Module;
  static _cache = sharedCache;
  static _extensions = sharedExtensions;
  static _nodeModulePaths = nodeModulePaths;
  static _resolveFilename(request: string, parent?: { filename?: string; path?: string; paths?: string[] }): string {
    if (process.getBuiltinModule(request) !== undefined) return request;
    const dynReq = (globalThis as Record<string, unknown>).__velaDynamicRequire as
      | ((req: string, p: unknown, c: Record<string, unknown>, ro: boolean) => { value: unknown } | undefined)
      | undefined;
    if (typeof dynReq === 'function') {
      const hit = dynReq(request, parent, sharedCache, true);
      if (hit !== undefined) return hit.value as string;
    }
    const error = new Error(`Cannot find module '${request}'`);
    ObjectDefineProperty(error, 'code', { __proto__: null, value: 'MODULE_NOT_FOUND', writable: true, enumerable: true, configurable: true });
    throw error;
  }

  constructor(id = '', parent: unknown = null) {
    const pathMod = process.getBuiltinModule('node:path') as { dirname: (p: string) => string };
    this.id = id;
    this.path = id ? pathMod.dirname(id) : '';
    this.exports = {};
    this.filename = id || null;
    this.loaded = false;
    this.children = [];
    this.paths = [];
    this.parent = parent;
  }

  require(id: string): unknown {
    return makeRuntimeRequire(this.filename || this.id || process.cwd(), this)(id);
  }

  _compile(content: string, filename: string): unknown {
    const pathMod = process.getBuiltinModule('node:path') as { dirname: (p: string) => string };
    const dirname = pathMod.dirname(filename);
    this.filename = filename;
    this.path = dirname;
    if (this.paths.length === 0) {
      this.paths = nodeModulePaths(dirname);
    }
    const req = makeRuntimeRequire(filename, this);
    let src = content;
    if (StringPrototypeStartsWith(src, '#!')) {
      const nl = src.indexOf('\n');
      src = nl >= 0 ? StringPrototypeSlice(src, nl) : '';
    }
    const evalCode = (globalThis as Record<string, unknown>).__velaEvalCode as
      | ((code: string, fname?: string) => unknown)
      | undefined;
    if (typeof evalCode !== 'function') {
      throw new Error('Module._compile requires runtime evaluation support');
    }
    const wrapped = `(function(exports, require, module, __filename, __dirname) {\n${src}\n})`;
    const fn = evalCode(wrapped, filename) as (
      exports: unknown,
      require: unknown,
      module: unknown,
      filename: string,
      dirname: string,
    ) => unknown;
    const result = fn.call(this.exports, this.exports, req, this, filename, dirname);
    this.loaded = true;
    return result;
  }
}
Module.Module = Module;

// Vela: Node's ES module facade for a built-in, written out: `module.exports` as the
// default and `"module.exports"` export, and each of its properties by name.
export default Module;
export { Module as 'module.exports', Module, builtinModules, isBuiltin, createRequire };
