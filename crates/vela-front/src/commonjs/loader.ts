// Node's CommonJS loader (lib/internal/modules/cjs/loader.js), the one `Module` of a
// program: the compiler links every CommonJS module to it (`load`), and `node:module` and
// the modules `require` finds only at runtime use the same class, cache and errors.
// Without a [Host] (a program embedded without Node's library) only what the compiler
// linked can be required.

type Dispatch = (request: string, parent: Module) => unknown;
type Resolve = (request: string, parent: Module) => string;
export type Wrapper = (exports: unknown, require: Require, module: Module, filename: string, dirname: string) => unknown;
type Extension = (module: Module, filename: string) => void;

export interface Require {
  (id: string): unknown;
  resolve: ((request: string, options?: { paths?: string[] }) => string) & { paths: (request: string) => string[] | null };
  main: Module | undefined;
  extensions: Record<string, Extension>;
  cache: Record<string, Module>;
}

/** What loading a file while the program runs needs. */
export interface Host {
  /** A built-in module, or undefined when `id` is not one. */
  builtin(id: string): unknown;
  /** The file `request` names for a module in `directory`, or undefined. */
  resolve(request: string, directory: string, conditions?: string[], from?: string): string | undefined;
  cwd(): string;
  read(filename: string): string;
  /** The function Node wraps a module in, or undefined when `source` is an ES module. */
  compile(source: string, filename: string, format?: string | null): Wrapper | undefined;
  /** What `source`, a file wrapped by a program's own `Module.wrap`, evaluates to as a script. */
  script(source: string, filename: string): unknown;
  /** Runs an ES module: what `require` of it gives. */
  evaluate(filename: string): unknown;
  /** Not with `--no-require-module`: `require` of an ES module throws. */
  requiresModules: boolean;
  /** One of Node's internal errors. */
  error(code: string, argument: string, value?: unknown): Error & { code?: string };
  /** Tells of a `require` of an ES module (`--trace-require-module`): `by` is the function that was called. */
  required: ((filename: string, from: string | undefined, by: Function) => void) | undefined;
  /** Where the graph of the ES module awaits at its top level (`--experimental-print-required-tla`). */
  awaits: ((filename: string) => unknown[]) | undefined;
  /** The `package.json` that governs the file. */
  packageOf(filename: string): string | undefined;
  /** Node's format of the file from its name and package. */
  format(filename: string): string | undefined;
  /** Node's `runEntryPointWithESMLoader`: imports the program's main file. */
  importMain(filename: string): Promise<unknown> | undefined;
  /** The same for evaluated code, the ES module at `url`. */
  evaluateMain(url: string, source: string, typescript: boolean): Promise<unknown>;
  /** Starts the hooks of `--experimental-loader`. */
  useLoaders(): void;
  addon(module: Module, filename: string): void;
  /** `util.types.isProxy`. */
  isProxy(value: unknown): boolean;
  /** `process.emitWarning`. */
  warn(message: string): void;
  /** `util.inspect`. */
  inspect(value: unknown): string;
  /** What the `module.require` tracing channel puts around a `require`, once
   * `diagnostics_channel` is loaded. */
  requireTracer(): ((id: string, parentFilename: string | undefined, load: () => unknown) => unknown) | undefined;
  /** An environment variable, as Node's `safeGetenv` reads it. */
  env(name: string): string | undefined;
  /** `process.execPath`. */
  execPath(): string;
  /** `path.resolve`. */
  resolvePath(...segments: string[]): string;
}

/** What the hooks of `module.registerHooks` say a request is. */
export interface Resolved {
  /** Undefined until a hook asks: the default resolution makes no URL. */
  url?: string;
  format?: string | null;
  filename: string;
}

/** What they give for a module. */
export interface Loaded {
  format?: string | null;
  source?: unknown;
}

/** The steps of `require` that go through hooks, while `module.registerHooks` has any. */
export interface Hooks {
  /** `resolve` is the search without hooks. */
  resolve(
    request: string,
    parentURL: string | undefined,
    /** Asked by code whose source hooks of `module.register` gave. */
    customized: boolean,
    /** For `require.resolve`, which loads nothing. */
    resolving: boolean,
    resolve: (request: string, conditions: string[] | undefined) => Resolved,
  ): Resolved;
  /** `format`: what is known of it, `"builtin"` for a built-in module. */
  load(url: string, format: string | null | undefined, filename: string): Loaded;
  /** Whether hooks of `module.register` gave the source of this file. */
  customized(filename: string): boolean;
  /** The URL of what `require` knows as `filename`. */
  url(filename: string): string;
  /** `Host.evaluate` for a module whose source the hooks gave. */
  evaluate(url: string, format: string, source: string): unknown;
}

interface CodedError extends Error {
  code?: string;
  requireStack?: string[];
}

let host: Host | undefined;
export function setHost(given: Host): void {
  host = given;
  Module._initPaths();
}

let hooks: Hooks | undefined;
/** Whether there ever were any: what they answered for a `require` stays. */
let hadHooks = false;
/** `undefined` once no hook is left. */
export function setHooks(given: Hooks | undefined): void {
  hooks = given;
  hadHooks = true;
}
/** Node's `kURL`, `kFormat` and `kModuleSource` of a module loaded while there were hooks. */
const hooked = new WeakMap<Module, { url: string; format?: string | null; source?: string }>();
/** Node's `relativeResolveCache`, by directory and request: each is resolved once. */
const requested: Record<string, Record<string, string>> = Object.create(null);

/** Node's `modulePaths`: the global lookup directories `Module._initPaths` found. */
let modulePaths: string[] = [];

const hasOwnProperty = Object.prototype.hasOwnProperty;
// As they were at the start: these run after code of the program, which may replace `Object` and the like.
const { getPrototypeOf, setPrototypeOf, getOwnPropertyDescriptor, defineProperty, create, assign, keys, prototype: objectPrototype } = Object;
const { isArray } = Array;
const { parse } = JSON;
const { toString: tagOf } = objectPrototype;
const stringOf = String;
// The same of the rest: the program may replace them before its first `require`.
const { Boolean, Error, TypeError, decodeURIComponent } = globalThis;
export const cache: Record<string, Module> = create(null);
let mainModule: Module | undefined;
/** The main file's import, when it turned out to be an ES module. */
let mainImport: Promise<unknown> | undefined;

/** `-e` / stdin have no main module: drop the stub entry the CLI compiled. */
export function unsetMain(): void {
  if (mainModule === undefined) return;
  const filename = mainModule.filename;
  if (filename !== null) delete cache[filename];
  mainModule = undefined;
}
const parents = new WeakMap<Module, Module | null | undefined>();
/** How a module the compiler linked finds what its code asks for. */
const dispatchers = new WeakMap<Module, Dispatch>();

function directoryOf(filename: string): string {
  const slash = filename.lastIndexOf("/");
  return slash < 0 ? "." : slash === 0 ? "/" : filename.slice(0, slash);
}

function hosted(): Host {
  if (host === undefined) throw new Error("require.extensions is not supported");
  return host;
}

const typescript = /\.(?:[cm]?ts|tsx)$/;
const extensions: Record<string, Extension> = create(null);
extensions[".js"] = (module, filename) => {
  const source = sourceOf(module, filename);
  let format = hooked.get(module)?.format;
  if (format == null) {
    if (typescript.test(filename)) format = hosted().format(filename) ?? "typescript";
    else if (filename.endsWith(".cjs")) format = "commonjs";
  }
  module._compile(source, filename, format);
};
extensions[".json"] = (module, filename) => {
  const text = sourceOf(module, filename);
  try {
    module.exports = parse(text.charCodeAt(0) === 0xfeff ? text.slice(1) : text);
  } catch (error) {
    if (error instanceof Error) error.message = filename + ": " + error.message;
    throw error;
  }
};
extensions[".node"] = (module, filename) => {
  hosted().addon(module, filename);
};

/** Node's `findLongestRegisteredExtension`. */
function extensionOf(filename: string): string {
  const name = filename.slice(filename.lastIndexOf("/") + 1);
  for (let at = name.indexOf(".", 1); at !== -1; at = name.indexOf(".", at + 1)) {
    const extension = name.slice(at);
    if (extension !== "." && extensions[extension]) return extension;
  }
  return ".js";
}

interface ResolveOptions {
  paths?: string[];
  conditions?: string[];
}

export class Module {
  id: string;
  path: string;
  exports: unknown;
  filename: string | null;
  loaded: boolean;
  children: Module[];
  declare paths: string[];

  /** `node:module`'s, once that is loaded. */
  declare static runMain?: (main?: string) => void;
  static _cache = cache;
  static _extensions = extensions;
  static _nodeModulePaths = nodeModulePaths;
  // Node's `Module.globalPaths`: a copy of the global lookup directories, for introspection.
  static globalPaths: string[] = [];
  // Node's `Module._initPaths`: `NODE_PATH`, then ~/.node_modules, ~/.node_libraries and
  // $PREFIX/lib/node, where `process.execPath` is $PREFIX/bin/node.
  static _initPaths(): void {
    if (host === undefined) return;
    const homeDir = host.env("HOME");
    const nodePath = host.env("NODE_PATH");
    const prefixDir = host.resolvePath(host.execPath(), "..", "..");
    const paths = [host.resolvePath(prefixDir, "lib", "node")];
    if (homeDir) {
      paths.unshift(host.resolvePath(homeDir, ".node_libraries"));
      paths.unshift(host.resolvePath(homeDir, ".node_modules"));
    }
    if (nodePath) {
      paths.unshift(...nodePath.split(":").filter(Boolean));
    }
    modulePaths = paths;
    Module.globalPaths = modulePaths.slice();
  }
  static _resolveLookupPaths(request: string, parent?: Module | null): string[] | null {
    if (host?.builtin(request) !== undefined) return null;
    // Check for node modules paths.
    if (
      request.charAt(0) !== "." ||
      (request.length > 1 && request.charAt(1) !== "." && request.charAt(1) !== "/")
    ) {
      let paths: string[];
      if (parent?.paths?.length) {
        paths = modulePaths.slice();
        paths.unshift(...parent.paths);
      } else {
        paths = modulePaths;
      }
      return paths.length > 0 ? paths : null;
    }
    // In REPL, parent.filename is null.
    if (!parent || !parent.id || !parent.filename) return ["."];
    return [directoryOf(parent.filename)];
  }
  static wrapper = ["(function (exports, require, module, __filename, __dirname) { ", "\n});"];
  static wrap(script: string): string {
    return Module.wrapper[0] + script + Module.wrapper[1];
  }

  static _resolveFilename(request: string, parent?: Module | null, _isMain?: boolean, options?: ResolveOptions): string {
    const found = resolveRequest(request, parent, options);
    if (found === undefined) throw notFoundError(request, parent);
    return found;
  }

  static _load(request: string, parent?: Module | null, isMain = false): unknown {
    return hadHooks ? loadHooked(request, parent, isMain) : loadPlain(request, parent, isMain);
  }

  constructor(id = "", parent?: Module | null) {
    this.id = id;
    this.path = directoryOf(id);
    this.exports = {};
    parents.set(this, parent);
    updateChildren(parent, this, false);
    this.filename = null;
    this.loaded = false;
    this.children = [];
  }

  get parent(): Module | null | undefined {
    return parents.get(this);
  }

  set parent(value: Module | null | undefined) {
    parents.set(this, value);
  }

  require(id: string): unknown {
    validateString(id, "id");
    if (id === "") {
      const error: CodedError = new TypeError("The argument 'id' must be a non-empty string. Received ''");
      error.code = "ERR_INVALID_ARG_VALUE";
      throw error;
    }
    const tracer = host?.requireTracer();
    return tracer === undefined ? Module._load(id, this, false) : tracer(id, this.filename ?? undefined, () => Module._load(id, this, false));
  }

  load(filename: string): void {
    this.filename = filename;
    this.paths = nodeModulePaths(directoryOf(filename));
    const format = hooked.get(this)?.format;
    if (format != null) {
      extensions[format === "addon" ? ".node" : format === "json" ? ".json" : ".js"](this, filename);
    } else if (filename.endsWith(".mjs") && !extensions[".mjs"] && hooks === undefined) {
      if (!hosted().requiresModules) requireModuleError(filename, parents.get(this));
      this.exports = runRequired(this, () => hosted().evaluate(filename));
    } else {
      extensions[extensionOf(filename)](this, filename);
    }
    this.loaded = true;
    loadedExports(this);
  }

  _compile(content: string, filename: string, format?: string | null): unknown {
    const directory = directoryOf(filename);
    if (this.filename === null) this.filename = filename;
    if (this.paths === undefined) this.paths = nodeModulePaths(directory);
    let wrapper: Wrapper | undefined;
    if (format !== "module" && format !== "module-typescript") {
      try {
        // Outside it too: the function belongs to the context it is made in.
        wrapper = outsideVmContext(() => wrapSafe(content, filename, format));
      } catch (err) {
        internalBinding("util").decorateErrorStack(err);
        throw err;
      }
    }
    if (wrapper === undefined) {
      if (this === mainModule) {
        // An ES module is no `require.main`, and is imported.
        mainModule = undefined;
        mainImport = outsideVmContext(() => hosted().importMain(filename));
        return undefined;
      }
      if (!hosted().requiresModules) {
        // What only its syntax makes an ES module is CommonJS code that does not parse.
        const known = format ?? hosted().format(filename);
        if (known === undefined || known.startsWith("commonjs")) hosted().compile(content, filename, "commonjs");
        requireModuleError(filename, parents.get(this));
      }
      const given = hooks === undefined ? undefined : hooked.get(this);
      const asked = hooks;
      this.exports = runRequired(this, (): unknown =>
        given === undefined || asked === undefined
          ? hosted().evaluate(filename)
          : asked.evaluate(given.url, format === "typescript" ? "module-typescript" : format?.startsWith("module") ? format : "module", content),
      );
      return undefined;
    }
    return outsideVmContext(() => wrapper.call(this.exports, this.exports, requireOf(this), this, filename, directory));
  }
}
// An accessor, as in Node: `util.inspect` then shows a module without its class.
defineProperty(Module.prototype, "constructor", {
  get: function () {
    return Module;
  },
  enumerable: false,
  configurable: false,
});
const resolveFilename = Module._resolveFilename;
const { wrapper: ownWrapper, wrap: ownWrap } = Module;
const { 0: wrapperHead, 1: wrapperTail } = ownWrapper;

/** Whether the program has its own `Module.wrap` or `Module.wrapper`, which then wraps each
 * file compiled from here on. Looked at rather than trapped: a start costs nothing for it. */
function wrapperReplaced(): boolean {
  return Module.wrap !== ownWrap || Module.wrapper !== ownWrapper || ownWrapper[0] !== wrapperHead || ownWrapper[1] !== wrapperTail;
}

/** Node's `wrapSafe`: the function a file's source is, or undefined when it is an ES module. */
export function wrapSafe(content: string, filename: string, format?: string | null): Wrapper | undefined {
  // What is TypeScript or said to be a module is never wrapped by the program.
  if (wrapperReplaced() && (format == null || format === "" || format === "commonjs")) {
    return hosted().script(Module.wrap(content), filename) as Wrapper;
  }
  return hosted().compile(content, filename, format);
}

/** Whether what `--require` names is loading: the program's roots around those say so. */
let preloading = false;
export function setPreloading(now: boolean): void {
  preloading = now;
}
defineProperty(Module.prototype, "isPreloading", { get: () => preloading });

function updateChildren(parent: Module | null | undefined, child: Module, scan: boolean): void {
  const children = parent?.children;
  if (children && !(scan && children.includes(child))) {
    children.push(child);
  }
}

function resolveRequest(request: string, parent?: Module | null, options?: ResolveOptions): string | undefined {
  if (host === undefined) return undefined;
  if (host.builtin(request) !== undefined) return request;
  if (options?.paths === undefined) return host.resolve(request, parent?.path || host.cwd(), options?.conditions, parent?.filename ?? undefined);
  if (!isArray(options.paths)) throw host.error("ERR_INVALID_ARG_VALUE", "options.paths", options.paths);
  for (const path of options.paths) {
    const found = host.resolve(request, path, options.conditions, parent?.filename ?? undefined);
    if (found !== undefined) return found;
  }
  return undefined;
}

/** Node's `loadSource`: the text of `module`, which the hooks are asked for once. */
function sourceOf(module: Module, filename: string): string {
  const known = hooked.get(module);
  if (known?.source !== undefined) return known.source;
  if (hooks === undefined) return hosted().read(filename);
  const url = known?.url ?? hooks.url(filename);
  const format = known?.format ?? hosted().format(filename);
  const given = hooks.load(url, format, filename);
  const source = given.source as string;
  hooked.set(module, { url, format: given.format ?? format, source });
  return source;
}

/** Node's `resolveForCJSWithHooks`. `options`: `require.resolve`'s, whose built-in modules are
 * only those there are. */
function resolveHooked(request: string, parent: Module | null | undefined, isMain: boolean, asked: Hooks, options?: ResolveOptions): Resolved {
  const parentURL = parent ? (hooked.get(parent)?.url ?? (parent.filename ? asked.url(parent.filename) : undefined)) : undefined;
  return asked.resolve(request, parentURL, parent != null && customized.has(parent), options !== undefined, (request, conditions) => {
    if (options === undefined && request.startsWith("node:")) {
      if (host?.builtin(request) === undefined) unknownBuiltin(request);
      return { url: request, format: "builtin", filename: request.slice(5) };
    }
    return { filename: stringOf(Module._resolveFilename(request, parent, isMain, conditions === undefined ? options : { ...options, conditions })) };
  });
}

/** The module that `request` gave before in the directory of `parent`, if it is still loaded. */
function loadedBefore(request: string, parent: Module | null | undefined): Module | undefined {
  const earlier = parent ? requested[parent.path]?.[request] : undefined;
  return earlier === undefined ? undefined : cache[earlier];
}

/** Node's `Module._load` with hooks. */
function loadHooked(request: string, parent: Module | null | undefined, isMain: boolean): unknown {
  const again = loadedBefore(request, parent);
  if (again !== undefined) return exportsOf(again, parent);
  const asked = hooks;
  if (asked === undefined) return loadPlain(request, parent, isMain);
  const { url = "", format, filename } = resolveHooked(request, parent, isMain, asked);
  let given: Loaded | undefined;
  const cached = request === url && request.startsWith("node:") ? undefined : cache[filename];
  if (cached !== undefined) return exportsOf(cached, parent);
  const builtin = host?.builtin(url.startsWith("node:") ? url : filename);
  if (builtin !== undefined) {
    given = asked.load(url, format || "builtin", filename);
    if (!given.format || given.format === "builtin") return builtin;
  }
  if (parent) (requested[parent.path] ??= create(null))[request] = filename;
  return loadOnce(filename, parent, isMain, (module) => {
    hooked.set(module, { url, format: given === undefined ? format : given.format, source: given?.source as string | undefined });
    module.load(filename);
  });
}

function loadPlain(request: string, parent: Module | null | undefined, isMain: boolean): unknown {
  // A program that replaced `_resolveFilename` decides for every module.
  const dispatch = parent && Module._resolveFilename === resolveFilename ? dispatchers.get(parent) : undefined;
  return dispatch === undefined ? loadFile(request, parent, isMain) : dispatch(request, parent as Module);
}

/** `require` of what the compiler did not link: a built-in or a file, loaded once. */
function loadFile(request: string, parent: Module | null | undefined, isMain: boolean): unknown {
  if (hooks !== undefined) return loadHooked(request, parent, isMain);
  const again = loadedBefore(request, parent);
  if (again !== undefined) return exportsOf(again, parent);
  // A program that replaced `_resolveFilename` is asked for `fs` too, and not for `node:fs`.
  const scheme = request.startsWith("node:");
  if (scheme || Module._resolveFilename === resolveFilename) {
    const builtin = host?.builtin(request);
    if (builtin !== undefined) {
      // What a program puts in `require.cache` under a built-in's name stands for it, but not
      // for the `node:` spelling.
      const stand = scheme ? undefined : Module._cache[request];
      return stand === undefined ? builtin : stand.exports;
    }
    // `require.resolve` of one says only that it is not found.
    if (scheme) unknownBuiltin(request);
  }
  const filename = Module._resolveFilename(request, parent, isMain);
  // Resolved by the program's own `_resolveFilename`, it may be a built-in after all.
  const given = host?.builtin(filename);
  if (given !== undefined) return given;
  if (parent) (requested[parent.path] ??= create(null))[request] = filename;
  return loadOnce(filename, parent, isMain, (module) => module.load(filename));
}

/** Runs the program's main file, after what is loaded before it. `imported`: by the loader of
 * ES modules, as Node does after an `--import`. A promise when it is one. */
export function runMain(filename: string, imported: boolean, replaced: boolean): Promise<unknown> | undefined {
  if (imported) importedEntry = filename;
  // What `--require` loads may have put its own in the place of `Module.runMain`: what
  // `--import` does comes too late in Node.
  if (replaced && Module.runMain !== undefined) Module.runMain(filename);
  else runFile(filename);
  return mainImport;
}

/** The main file, when the loader of ES modules has it. */
let importedEntry: string | undefined;

/** Node's `Module.runMain`. */
export function runFile(filename: string): void {
  if (filename === importedEntry) {
    mainImport = hosted().importMain(filename);
    return;
  }
  // `_load` says that one is not there.
  const path = host?.resolve(host.resolvePath(filename), host.cwd());
  if (path !== undefined && host?.format(path)?.startsWith("module")) mainImport = host.importMain(path);
  else Module._load(filename, null, true);
}

/** Runs the ES module `source` that the command line gives, after what is loaded before it. */
export function runEvaluated(url: string, source: string, typescript: boolean): Promise<unknown> {
  return hosted().evaluateMain(url, source, typescript);
}

/** Starts the hooks the command line names. */
export function useLoaders(): void {
  hosted().useLoaders();
}

/** The main file as Node's loader of ES modules runs a CommonJS one. */
export function importedMain(filename: string, given: { url: string; format?: string | null; source?: string } | undefined): Promise<unknown> | undefined {
  loadOnce(filename, undefined, true, (module) => {
    module.id = filename;
    if (given !== undefined) hooked.set(module, given);
    module.load(filename);
  });
  return mainImport;
}

/** The ES modules `require` runs now. */
const running = new Set<Module>();

/** Runs ES module `module` for `require`. */
function runRequired(module: Module, run: () => unknown): unknown {
  if (host?.required !== undefined && module.filename !== null) host.required(module.filename, parents.get(module)?.filename ?? undefined, Module.prototype.require);
  running.add(module);
  try {
    return outsideVmContext(run);
  } finally {
    running.delete(module);
  }
}

/** Node's `getExportsForCircularRequire`, for a module in the cache. */
function exportsOf(cached: Module, parent: Module | null | undefined): unknown {
  updateChildren(parent, cached, true);
  if (!cached.loaded && running.has(cached)) {
    const from = parents.get(cached);
    failed("ERR_REQUIRE_CYCLE_MODULE", "Cannot require() ES Module " + cached.filename + " in a cycle." + (from ? " (from " + from.filename + ")" : ""), false);
  }
  if (!cached.loaded) watchCycle(cached.exports);
  return cached.exports;
}

/** Node's `CircularRequirePrototypeWarningProxy`: the prototype a plain `module.exports` has
 * while its module is still loading and something else asks for it. */
const circular: object = new Proxy({}, {
  __proto__: null,
  get(target: Record<PropertyKey, unknown>, key: PropertyKey): unknown {
    // Transpiled code asks for `__esModule` of anything.
    if (key in target || key === "__esModule") return target[key as string];
    warnOfCycle(key);
    return undefined;
  },
  getOwnPropertyDescriptor(target: object, key: PropertyKey): PropertyDescriptor | undefined {
    if (hasOwnProperty.call(target, key) || key === "__esModule") return getOwnPropertyDescriptor(target, key);
    warnOfCycle(key);
    return undefined;
  },
} as ProxyHandler<object>);

function warnOfCycle(key: PropertyKey): void {
  host?.warn("Accessing non-existent property '" + stringOf(key) + "' of module exports inside circular dependency");
}

/** Node's `getExportsForCircularRequire`. */
function watchCycle(exports: unknown): void {
  if (
    typeof exports === "object" && exports !== null && host !== undefined && !host.isProxy(exports) &&
    getPrototypeOf(exports) === objectPrototype && !(exports as { __esModule?: unknown }).__esModule
  ) {
    setPrototypeOf(exports, circular);
  }
}

/** `module` has run: its exports are plain again. */
function loadedExports(module: Module): void {
  const exports = module.exports;
  if (typeof exports === "object" && exports !== null && host !== undefined && !host.isProxy(exports) && getPrototypeOf(exports) === circular) {
    setPrototypeOf(exports, objectPrototype);
  }
}

/** `require` of an ES module whose imports are still being run. */
export function requireCycle(filename: string, parent?: Module | null): never {
  const required = cache[filename];
  const from = parent ?? (required && parents.get(required));
  failed(
    "ERR_REQUIRE_CYCLE_MODULE",
    "Cannot require() ES Module " + filename + " in a cycle." + (from ? " (from " + from.filename + ")" : "") +
      " A cycle involving require(esm) is not allowed to maintain invariants mandated by the ECMAScript specification. Try making at least part of the dependency in the graph lazily loaded.",
    false,
  );
}

/** What a `require`d ES module and those it imports import, by file (CommonJS) or URL: none may
 * still be running. */
export function checkImports(
  imports: [key: string, specifier: string, from: string, commonjs: boolean][],
  evaluating: (url: string) => boolean,
): void {
  for (const [key, specifier, from, commonjs] of imports) {
    if (commonjs ? cache[key]?.loaded === false : evaluating(key)) {
      failed("ERR_REQUIRE_CYCLE_MODULE", "Cannot import " + (commonjs ? "CommonJS " : "") + "Module " + specifier + " in a cycle. (from " + from + ")", false);
    }
  }
}

/** The exports of the module `filename`, which `run` loads unless the cache has it. One
 * that throws while loading is forgotten: the next `require` tries again. */
function loadOnce(filename: string, parent: Module | null | undefined, isMain: boolean, run: (module: Module) => void): unknown {
  const cached = cache[filename];
  if (cached !== undefined) return exportsOf(cached, parent);
  const module = new Module(filename, parent);
  if (isMain) {
    mainModule = module;
    module.id = ".";
  }
  cache[filename] = module;
  let threw = true;
  try {
    run(module);
    threw = false;
  } finally {
    if (threw) {
      delete cache[filename];
      const children = parent?.children;
      const index = children ? children.indexOf(module) : -1;
      if (index !== -1) children?.splice(index, 1);
    }
  }
  return module.exports;
}

/** Runs a module body outside any active `vm` sandbox, then restores that sandbox. */
function outsideVmContext<T>(run: () => T): T {
  const root = globalThis as Record<string, unknown>;
  const suspend = root.__velaVmSuspend;
  const resume = root.__velaVmResume;
  if (typeof suspend !== "function" || typeof resume !== "function") return run();
  const saved = (suspend as () => unknown)();
  try {
    return run();
  } finally {
    (resume as (saved: unknown) => void)(saved);
  }
}

function quoted(text: string): string {
  let out = '"';
  for (let i = 0; i < text.length; i++) {
    const c = text[i];
    if (c === '"' || c === "\\") out += "\\" + c;
    else if (c === "\n") out += "\\n";
    else if (c === "\r") out += "\\r";
    else if (c === "\t") out += "\\t";
    else out += c;
  }
  return out + '"';
}

function received(value: unknown): string {
  if (value === null) return "null";
  if (value === undefined) return "undefined";
  switch (typeof value) {
    case "bigint":
      return "type bigint (" + value + "n)";
    case "number":
      if (value === 0) return 1 / value === -Infinity ? "type number (-0)" : "type number (0)";
      return "type number (" + value + ")";
    case "boolean":
      return "type boolean (" + value + ")";
    case "symbol":
      return "type symbol (" + stringOf(value) + ")";
    case "function":
      return "function " + value.name;
    case "object":
      if (value.constructor && "name" in value.constructor) return "an instance of " + value.constructor.name;
      return keys(value).length === 0 ? "[Object: null prototype] {}" : "[Object: null prototype]";
    default: {
      const given = stringOf(value);
      const text = given.length > 28 ? given.slice(0, 25) + "..." : given;
      return text.indexOf("'") === -1 ? "type string ('" + text + "')" : "type string (" + quoted(text) + ")";
    }
  }
}

function validateString(value: unknown, name: string): asserts value is string {
  if (typeof value !== "string") {
    const error: CodedError = new TypeError('The "' + name + '" argument must be of type string. Received ' + received(value));
    error.code = "ERR_INVALID_ARG_TYPE";
    throw error;
  }
}

/** `resolveLinked`: for a module the compiler linked, how its requests resolve. */
function makeRequire(module: Module, resolveLinked?: Resolve): Require {
  const resolve = function resolve(request: string, options?: { paths?: string[] }): string {
    validateString(request, "request");
    if (hooks !== undefined) {
      const { url, filename } = resolveHooked(request, module, false, hooks, options ?? {});
      return url === request && request.startsWith("node:") ? url : filename;
    }
    if (resolveLinked !== undefined && options?.paths === undefined && Module._resolveFilename === resolveFilename) {
      return resolveLinked(request, module);
    }
    return Module._resolveFilename(request, module, false, options);
  };
  const paths = function paths(request: string): string[] | null {
    validateString(request, "request");
    return Module._resolveLookupPaths(request, module);
  };
  const require = function require(path: string): unknown {
    return module.require(path);
  };
  return assign(require, {
    resolve: assign(resolve, { paths }),
    main: mainModule,
    extensions,
    cache,
  });
}

/** The modules whose source hooks of `module.register` gave: what they ask for is asked of those too. */
const customized = new WeakSet<Module>();

/** The `require` that `module`'s code is given. */
function requireOf(module: Module, resolveLinked?: Resolve): Require {
  const asked = hooks;
  if (asked === undefined || module.filename === null || !asked.customized(module.filename)) return makeRequire(module, resolveLinked);
  customized.add(module);
  // Node's `loadCJSModuleWithSpecialRequire`: less than the usual one.
  const require = function require(path: string): unknown {
    return module.require(path);
  };
  return assign(require, {
    resolve: function resolve(request: string): string {
      const { url, filename } = resolveHooked(request, module, false, asked, {});
      return url?.startsWith("node:") ? url : filename;
    },
    main: mainModule,
  }) as Require;
}

// Node's `Module._nodeModulePaths` on POSIX: each directory from `from` up, with
// `node_modules` appended, skipping directories that are themselves `node_modules`.
function nodeModulePaths(from: string): string[] {
  if (from === "/") return ["/node_modules"];
  const paths: string[] = [];
  const parts = from.split("/");
  // A virtual file system ends at its root (`/dev/null/vfs/0`).
  const virtual = from.startsWith("/dev/null/vfs/");
  for (let i = parts.length; i > (virtual ? 4 : 1); i--) {
    if (parts[i - 1] === "node_modules") continue;
    paths.push(parts.slice(0, i).join("/") + "/node_modules");
  }
  if (!virtual) paths.push("/node_modules");
  return paths;
}

const createRequireError = "must be a file URL object, file URL string, or absolute path string";

interface FileURL {
  href: string;
  protocol: string;
}

function invalidFilename(filename: unknown): never {
  const error: CodedError = new TypeError("The argument 'filename' " + createRequireError + ". Received " + inspectArgument(filename));
  error.code = "ERR_INVALID_ARG_VALUE";
  defineProperty(error, "toString", {
    value: function (this: Error) {
      return this.name + " [ERR_INVALID_ARG_VALUE]: " + this.message;
    },
    writable: true,
    configurable: true,
  });
  throw error;
}

// How Node's ERR_INVALID_ARG_VALUE shows the value (`util.inspect`), for what
// `createRequire` is given.
function inspectArgument(value: unknown): string {
  if (host !== undefined) {
    const inspected = host.inspect(value);
    return inspected.length > 128 ? inspected.slice(0, 128) + "..." : inspected;
  }
  if (typeof value === "string") return value.indexOf("'") === -1 ? "'" + value + "'" : quoted(value);
  if (typeof value === "bigint") return value + "n";
  if (typeof value === "symbol") return stringOf(value);
  if (typeof value === "function") return "[Function: " + value.name + "]";
  if (value === null || typeof value !== "object") return stringOf(value);
  return tagOf.call(value);
}

// Node's `fileURLToPath` on POSIX, for a `file:` URL (a string or a URL object).
function fileURLToPath(url: string | FileURL): string {
  const href = typeof url === "string" ? url : url.href;
  if (!href.startsWith("file:")) {
    const error: CodedError = new TypeError("The URL must be of scheme file");
    error.code = "ERR_INVALID_URL_SCHEME";
    throw error;
  }
  let rest = href.slice(5);
  if (rest.startsWith("//")) {
    rest = rest.slice(2);
    const slash = rest.indexOf("/");
    const host = slash === -1 ? rest : rest.slice(0, slash);
    if (host !== "" && host !== "localhost") {
      const error: CodedError = new TypeError('File URL host must be "localhost" or empty on darwin');
      error.code = "ERR_INVALID_FILE_URL_HOST";
      throw error;
    }
    rest = slash === -1 ? "/" : rest.slice(slash);
  }
  const end = rest.search(/[?#]/);
  const pathname = end === -1 ? rest : rest.slice(0, end);
  if (/%2f/i.test(pathname)) {
    const error: CodedError = new TypeError("File URL path must not include encoded / characters");
    error.code = "ERR_INVALID_FILE_URL_PATH";
    throw error;
  }
  return decodeURIComponent(pathname);
}

// Node's `Module.createRequire(filename)`: a `require` as a module at `filename` would
// have. `dispatch` and `resolveLinked` are what the compiler saw it asked for, if it did:
// they are for a file in `directory`, and one elsewhere may find others.
export function createRequire(filename: unknown, dispatch?: Dispatch, resolveLinked?: Resolve, directory?: string): Require {
  let filepath: string;
  // Hooks see the URL it was given, query and all.
  let url: string | undefined;
  if (typeof filename === "string" && filename.startsWith("/")) {
    filepath = filename;
  } else if (
    typeof filename === "string" ||
    (filename !== null && typeof filename === "object" && "href" in filename && typeof filename.href === "string" && "protocol" in filename && typeof filename.protocol === "string")
  ) {
    try {
      filepath = fileURLToPath(filename as string | FileURL);
      url = typeof filename === "string" ? filename : (filename as FileURL).href;
    } catch {
      invalidFilename(filename);
    }
  } else {
    invalidFilename(filename);
  }
  const proxyPath = filepath.endsWith("/") ? filepath + "noop.js" : filepath;
  const module = new Module(proxyPath);
  module.filename = proxyPath;
  if (url !== undefined) hooked.set(module, { url });
  module.paths = nodeModulePaths(module.path);
  if (directory !== undefined && directory !== module.path) return makeRequire(module);
  if (dispatch !== undefined) dispatchers.set(module, dispatch);
  return makeRequire(module, resolveLinked);
}

// Loads (once) the CommonJS module `filename` the compiler linked: `run(module, require)`
// runs its code.
export function load(
  filename: string,
  _dirname: string,
  paths: string[],
  parent: Module | null | undefined,
  isMain: boolean,
  dispatch: Dispatch,
  resolveLinked: Resolve,
  run: (module: Module, require: Require) => void,
): unknown {
  return loadOnce(filename, parent, isMain, (module) => {
    // Its function was made from the file as it is: a wrapper replaced since has the file compiled
    // anew. Not the main module's, which may be no file (`-e`'s stub).
    if (!isMain && wrapperReplaced()) return void module.load(filename);
    module.filename = filename;
    module.paths = paths;
    dispatchers.set(module, dispatch);
    outsideVmContext(() => run(module, requireOf(module, resolveLinked)));
    module.loaded = true;
    loadedExports(module);
  });
}

// `require` of an ES module: `evaluate()` runs it and gives what `require` returns.
export function loadModule(
  filename: string,
  _dirname: string,
  paths: string[],
  parent: Module | null | undefined,
  evaluate: () => unknown,
): unknown {
  return loadOnce(filename, parent, false, (module) => {
    module.filename = filename;
    module.paths = paths;
    module.exports = runRequired(module, evaluate);
    module.loaded = true;
  });
}

function requireStack(parent: Module | null | undefined): string[] {
  const stack: string[] = [];
  for (let cursor = parent; cursor; cursor = parents.get(cursor)) {
    stack.push(cursor.filename || cursor.id);
  }
  return stack;
}

function withStack(message: string, stack: string[]): string {
  return stack.length > 0 ? message + "\nRequire stack:\n- " + stack.join("\n- ") : message;
}

function notFoundError(request: string, parent: Module | null | undefined): CodedError {
  const stack = requireStack(parent);
  const error: CodedError = new Error(withStack("Cannot find module '" + request + "'", stack));
  error.code = "MODULE_NOT_FOUND";
  error.requireStack = stack;
  return error;
}

// A request the compiler did not link: found now, or the error for a missing module.
export function notFound(request: string, parent: Module, resolveOnly?: boolean): unknown {
  return resolveOnly ? Module._resolveFilename(request, parent) : loadFile(request, parent, false);
}

/** An error of Node's library: `argument` is what its class makes `message` of. */
function codedError(code: string, argument: string, message: string, typeError: boolean): CodedError {
  const plain = code === "MODULE_NOT_FOUND";
  if (host !== undefined && !plain) return host.error(code, argument);
  const error: CodedError = typeError ? new TypeError(message) : new Error(message);
  if (!plain) {
    defineProperty(error, "toString", {
      value: function (this: Error) {
        return this.name + " [" + code + "]: " + this.message;
      },
      writable: true,
      configurable: true,
    });
  }
  error.code = code;
  return error;
}

function unknownBuiltin(request: string): never {
  throw codedError("ERR_UNKNOWN_BUILTIN_MODULE", request, "No such built-in module: " + request, false);
}

// A resolution error.
export function failed(code: string, message: string, typeError: boolean, stack?: string[], awaits?: unknown[]): never {
  if (code === "ERR_UNKNOWN_BUILTIN_MODULE") unknownBuiltin(message);
  const error = codedError(code, message, message, typeError);
  if (stack !== undefined) {
    defineProperty(error, "requireStack", { value: stack, writable: true, configurable: true });
  }
  if (awaits !== undefined) {
    defineProperty(error, "topLevelAwaitLocations", { value: awaits, writable: true, configurable: true });
  }
  throw error;
}

// `require` of an ES module that awaits at its top level (or imports one that does).
export function requireAsyncModule(filename: string, parent?: Module | null): never {
  const required = cache[filename];
  const from = parent ?? (required && parents.get(required));
  // One that is known to await is not loaded.
  if (parent != null) host?.required?.(filename, parent.filename ?? undefined, Module.prototype.require);
  const awaits = host?.awaits?.(filename);
  const message =
    "require() cannot be used on an ESM graph with top-level await. Use import() instead." +
    (awaits === undefined ? " To see where the top-level await comes from, use --experimental-print-required-tla." : "") +
    "\nRequired module: " +
    filename;
  const stack = requireStack(from);
  failed("ERR_REQUIRE_ASYNC_MODULE", withStack(message, stack), false, stack, awaits);
}

// Before Node 22.12, or with `--no-require-module`, `require` of an ES module throws.
export function requireModuleError(filename: string, parent?: Module | null): never {
  const from = parent?.filename;
  const instead = " to a dynamic import() which is available in all CommonJS modules.";
  let message = "require() of ES Module " + filename + (from ? " from " + from : "") + " not supported.\n";
  if (filename.endsWith(".mjs")) {
    message += "Instead change the require of " + filename + instead;
  } else {
    const named = baseOf(filename);
    const name = from && named === baseOf(from) ? filename : named;
    let syntax = true;
    try {
      syntax = hosted().compile(hosted().read(filename), filename, "") === undefined;
    } catch {
      // Neither kind of module.
    }
    message += syntax
      ? "Instead change the require of " + name + " in " + from + instead
      : name + " is treated as an ES module file as it is a .js file whose nearest parent package.json contains \"type\": \"module\" which declares all .js files in that package scope as ES modules.\nInstead either rename " + name + " to end in .cjs, change the requiring code to use dynamic import() which is available in all CommonJS modules, or change \"type\": \"module\" to \"type\": \"commonjs\" in " + hosted().packageOf(filename) + " to treat all .js files as CommonJS (using .mjs for all ES modules instead).\n";
  }
  failed("ERR_REQUIRE_ESM", message, false);
}

function baseOf(filename: string): string {
  return filename.slice(filename.lastIndexOf("/") + 1);
}
// An export an ES module imports from a CommonJS one: an own property of its
// `module.exports` when it loaded; a getter that throws gives `undefined`.
export function value(exports: Record<string, unknown>, name: string): unknown {
  if (!hasOwnProperty.call(exports, name)) return undefined;
  try {
    return exports[name];
  } catch {
    return undefined;
  }
}
