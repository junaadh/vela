// What of Node.js v26.12.1's lib/internal/modules/esm/loader.js, module_job.js and translators.js
// (MIT: see crates/vela-node/LICENSE) `module.registerHooks`, `module.register` and preloads need. Without hooks
// Vela's compiler and its runtime loader walk the modules. With hooks the graph of an `import`
// is walked here, in Node's order, and the compiler is given every module's source and what its
// imports resolved to.

import { told } from 'node:internal/channel';
import { TextDecoder } from 'node:internal/encoding';
import { codes } from 'node:internal/errors';
import { type Hooks, importedMain, setHooks } from 'node:internal/modules/cjs/loader';
import {
  convertCJSFilenameToURL,
  convertURLToCJSFilename,
  type ImportAttributes,
  loadWithHooks,
  type ModuleLoadResult,
  type ModuleResolveResult,
  type ModuleSource,
  resolveWithHooks,
  validateLoadSloppy,
  validateLoadStrict,
} from 'node:internal/modules/customization_hooks';
import { formatOfFile } from 'node:internal/modules/esm/get_format';
import type { AsyncLoaderHooksOnLoaderHookWorker, AsyncLoaderHooksProxiedToLoaderHookWorker } from 'node:internal/modules/esm/hooks';
import { defaultLoadSync, throwUnknownModuleFormat } from 'node:internal/modules/esm/load';
import { defaultResolve, importMetaResolve } from 'node:internal/modules/esm/resolve';
import { getOptionValue } from 'node:internal/options';
import { isURL, pathToFileURL } from 'node:internal/url';
import { noteCode } from 'node:internal/source_map/source_map_cache';
import { getDeprecationWarningEmitter, loadFor } from 'node:internal/util';
import { existsSync, readFileSync } from 'node:fs';
import { isBuiltin } from 'node:module';
import { extname, isAbsolute, join } from 'node:path';
import { commonjsNames, evalCode, evalHooked, hasModule, moduleRequests } from 'vela:eval';

const {
  ArrayIsArray,
  ArrayPrototypeJoin,
  ArrayPrototypeMap,
  ArrayPrototypePush,
  JSONStringify,
  ObjectCreate,
  ObjectFreeze,
  SafeMap,
  SafeSet,
  StringPrototypeEndsWith,
  StringPrototypeSlice,
  StringPrototypeSplit,
  StringPrototypeStartsWith,
  encodeURIComponent,
  Promise,
} = primordials;
const { importFrom, importJob, isModuleLinked, moduleJob, setImportHooks } = internalBinding('contextify');
const { decorateErrorStack } = internalBinding('util');

function noAttributes(): ImportAttributes {
  return ObjectCreate(null) as ImportAttributes;
}

/** The module that Vela loads what `--import` names from: hooks are told its directory, as in Node. */
const kPreload = '/[preload].mjs';

/** What Node calls evaluated code. */
const kEvaluated = '[eval1]';

/** The URL of the module in file `path`. Evaluated code, which Vela holds as `[eval1].mjs` or `.mts`, has Node's. */
function moduleURL(path: string): string {
  if (StringPrototypeEndsWith(path, kPreload)) { return pathToFileURL(StringPrototypeSlice(path, 0, path.length - kPreload.length + 1)).href; }
  const at = path.length - kEvaluated.length - '.mjs'.length;
  const evaluated = StringPrototypeStartsWith(path, `/${kEvaluated}.m`, at - 1);
  return evaluated ? pathToFileURL(StringPrototypeSlice(path, 0, at)).href + kEvaluated : pathToFileURL(path).href;
}

/** The formats the compiler takes: text it can read. */
function isCompiled(format: string): boolean {
  return format === 'module' || format === 'commonjs' || format === 'json' || format === 'text' || format === 'module-typescript' ||
    format === 'commonjs-typescript' || format === 'typescript';
}

/** What the compiler knows the module at `url` by: imported as text it is another one. */
function named(url: string, attributes: ImportAttributes): string {
  return attributes.type === 'text' ? `${url}\0text` : url;
}

/** A module as the compiler takes it: its name (see `named`), format, source, and each specifier with its URL. */
interface LinkedModule {
  url: string;
  format: string;
  source: string;
  imports: string[];
}
type Graph = InstanceType<typeof SafeMap<string, LinkedModule>>;

/**
 * A walk of the graph, which yields what the hooks answer and goes on with it. On the worker of
 * `module.register` those are promises; the program's own thread has the answers at once.
 */
type Walk<Result> = Generator<unknown, Result, unknown>;

function walkNow<Result>(walk: Walk<Result>): Result {
  let step = walk.next();
  while (!step.done) { step = walk.next(step.value); }
  return step.value;
}

async function walkAwaiting<Result>(walk: Walk<Result>): Promise<Result> {
  let step = walk.next();
  while (!step.done) {
    let answer: unknown;
    try {
      answer = await step.value;
    } catch (error) {
      step = walk.throw(error);
      continue;
    }
    step = walk.next(answer);
  }
  return step.value;
}

/** A CommonJS module without a source: `require`'s loader runs the file, with what the program changed in it. */
function commonjsFacade(url: string): Pick<LinkedModule, 'format' | 'source' | 'imports'> {
  const filename = convertURLToCJSFilename(url);
  const names = commonjsNames(filename);
  let source = `import M from 'node:module'; const m = M._load(${JSONStringify(filename)}, undefined, false); ` +
    'const own = (name) => { try { return Object.hasOwn(m, name) ? m[name] : undefined; } catch {} }; ' +
    'export { m as default, m as "module.exports" };';
  for (let i = 0; i < names.length; i++) {
    if (names[i] === 'default' || names[i] === 'module.exports') { continue; }
    const name = JSONStringify(names[i]);
    source += ` const $${i} = own(${name}); export { $${i} as ${name} };`;
  }
  return { format: 'module', source, imports: ['node:module', 'node:module'] };
}

/** The loads of `import` and `require` while there are hooks. */
class HookedLoader {
  readonly #conditions: readonly string[];
  readonly #requireConditions: readonly string[];
  /** What was loaded so far, by URL: a module is loaded once. */
  readonly #loaded = new SafeSet<string>();
  /** The CommonJS modules, by file, whose source hooks of `module.register` gave: those are asked
   * for what they `require` too. */
  readonly #customized = new SafeSet<string>();
  /** The files `require`'s loader is to run for an `import` that has asked the hooks. */
  readonly #asked = new SafeSet<string>();
  /** The files those did `require`. */
  readonly #wanted = new SafeSet<string>();
  /** The URL of the main file, when it is a CommonJS module. */
  #commonjsMain: string | undefined;
  /** The hooks of `module.register`, when this is the program's thread. */
  asked: AsyncLoaderHooksProxiedToLoaderHookWorker | undefined;
  /** The same when it is their worker's. */
  own: AsyncLoaderHooksOnLoaderHookWorker | undefined;

  constructor() {
    const user = getOptionValue('--conditions') as string[];
    const addons = getOptionValue('--no-addons') ? [] : ['node-addons'];
    const sync = getOptionValue('--require-module') ? ['module-sync'] : [];
    this.#conditions = ObjectFreeze(['node', 'import', ...sync, ...addons, ...user]);
    this.#requireConditions = ObjectFreeze(['require', 'node', ...addons, ...user, ...sync]);
  }

  get conditions(): readonly string[] {
    return this.#conditions;
  }

  resolve(specifier: string, parentURL: string | undefined, attributes: ImportAttributes): ModuleResolveResult {
    return resolveWithHooks(specifier, parentURL, attributes, this.#conditions, (name, context) =>
      (this.asked === undefined ? defaultResolve(name, context, this.#conditions) :
        this.asked.resolveSync(name, context.parentURL, context.importAttributes)));
  }

  #load(url: string, format: string | null | undefined, attributes: ImportAttributes): ModuleLoadResult {
    return loadWithHooks(url, format, attributes, this.#conditions, (from, context) => {
      if (this.asked === undefined) { return defaultLoadSync(from, context); }
      const { format, importAttributes } = context;
      const result = this.asked.loadSync(from, { format, importAttributes });
      if (result.source != null && (result.format === 'commonjs' || result.format === 'commonjs-typescript')) {
        this.#customized.add(convertURLToCJSFilename(url));
      }
      return result;
    }, validateLoadSloppy);
  }

  /** Whether hooks of `module.register` answer here. */
  get #registered(): boolean {
    return this.asked !== undefined || this.own !== undefined;
  }

  #has(url: string): boolean {
    return this.#loaded.has(url) || isModuleLinked(url) || hasModule(url);
  }

  /** Loads the module at `url` and, depth first, what it imports, unless it is there. */
  *#link(url: string, format: string | null | undefined, attributes: ImportAttributes, graph: Graph): Walk<void> {
    const name = named(url, attributes);
    if (graph.has(name) || this.#has(name)) { return; }
    const result = (yield this.own === undefined ? this.#load(url, format, attributes) :
      this.own.load(url, { format, importAttributes: attributes })) as ModuleLoadResult;
    if (result.format === 'builtin') {
      if (!isBuiltin(url)) { throw new codes.ERR_UNKNOWN_BUILTIN_MODULE(url); }
      this.#loaded.add(url);
      return;
    }
    yield* this.#add(url, result, graph, name);
  }

  *#add(url: string, result: ModuleLoadResult, graph: Graph, name = url): Walk<void> {
    const { format } = result;
    if (format == null || !isCompiled(format)) { throwUnknownModuleFormat(url, format); }
    if (format === 'text' && result.source == null) {
      throw new codes.ERR_INVALID_RETURN_PROPERTY_VALUE('string, array buffer, or typed array', 'load', 'source', result.source);
    }
    if (result.source == null && this.#registered) {
      graph.set(name, { url: name, ...commonjsFacade(url) });
      this.#asked.add(convertURLToCJSFilename(url));
      return;
    }
    // A CommonJS module without a source is one the file has.
    const source = result.source == null ? readFileSync(convertURLToCJSFilename(url), 'utf8') as string : textOf(result.source);
    const imports: string[] = [];
    graph.set(name, { url: name, format, source, imports });
    const requests = moduleRequests(url, format, source);
    if (requests === undefined) { return; }
    for (let i = 0; i < requests.length; i += 2) {
      const attributes = noAttributes();
      if (requests[i + 1] !== '') { attributes.type = requests[i + 1]; }
      const found = (yield this.own === undefined ? this.resolve(requests[i], url, attributes) :
        this.own.resolve(requests[i], url, attributes)) as ModuleResolveResult;
      const given = found.importAttributes ?? attributes;
      ArrayPrototypePush(imports, named(requests[i], attributes), named(found.url, given));
      yield* this.#link(found.url, found.format, given, graph);
    }
  }

  /** Runs `code`, which asks for a module of `graph`. `name`: what the compiler knows it by. */
  #evaluate(code: string, name: string, graph: Graph): unknown {
    const given: string[] = [];
    const urls: string[] = [];
    for (const { 1: module } of graph) {
      // Another `import` was faster while this one waited for hooks.
      if (this.#has(module.url)) { continue; }
      ArrayPrototypePush(urls, module.url);
      noteCode(module.url, module.source);
      ArrayPrototypePush(given, module.url, module.format, module.source, `${module.imports.length / 2}`);
      for (let i = 0; i < module.imports.length; i++) { ArrayPrototypePush(given, module.imports[i]); }
    }
    const job = evalHooked(code, name, given);
    for (let i = 0; i < urls.length; i++) { this.#loaded.add(urls[i]); }
    return job;
  }

  *#import(specifier: string, attributes: ImportAttributes | undefined, parent: string, deferred: boolean): Walk<unknown> {
    const wanted = attributes ?? noAttributes();
    const parentURL = isAbsolute(parent) ? moduleURL(parent) : parent;
    const { url, format, importAttributes } = (yield this.own === undefined ? this.resolve(specifier, parentURL, wanted) :
      this.own.resolve(specifier, parentURL, wanted)) as ModuleResolveResult;
    const graph: Graph = new SafeMap();
    const given = importAttributes ?? wanted;
    const name = named(url, given);
    if (moduleJob(name) === undefined) { yield* this.#link(url, format, given, graph); }
    const asked = deferred ? `${name}\0defer` : name;
    return moduleJob(asked) ?? this.#evaluate(`import(${JSONStringify(asked)})`, '<import>.mjs', graph);
  }

  /** The job of `import(specifier)` in `parent`, a file or a module's URL; of `import.defer` when `deferred`. */
  import(specifier: string, attributes: ImportAttributes | undefined, parent: string, deferred = false): unknown {
    const walk = this.#import(specifier, attributes, parent, deferred);
    if (this.own !== undefined) { return walkAwaiting(walk); }
    try {
      return walkNow(walk);
    } catch (error) {
      if ((error as { code?: unknown } | null | undefined)?.code === 'ERR_ASYNC_LOADER_REQUEST_NEVER_SETTLED') {
        return new Promise(() => {});
      }
      throw error;
    }
  }

  /** Imports the main file. A CommonJS one is run with `require`'s hooks, as Node does. */
  main(filename: string): Promise<unknown> | undefined {
    const attributes = noAttributes();
    const found = this.resolve(pathToFileURL(filename).href, undefined, attributes);
    const { url } = found;
    if (url === this.#commonjsMain) { return undefined; }
    // A preload imported it, or it runs and calls `Module.runMain`.
    if (this.#has(url)) { return importMainJob(() => moduleJob(url) ?? this.#evaluate(`import(${JSONStringify(url)})`, '<entry>.mjs', new SafeMap())); }
    const result = this.#load(url, found.format, found.importAttributes ?? attributes);
    const { format, source } = result;
    if (format === 'commonjs' || format === 'commonjs-typescript') {
      this.#commonjsMain = url;
      return importedMain(convertURLToCJSFilename(url), { url, format, source: source == null ? undefined : textOf(source) });
    }
    return importMainJob(() => {
      const graph: Graph = new SafeMap();
      walkNow(this.#add(url, result, graph));
      return this.#evaluate(`import(${JSONStringify(url)})`, '<entry>.mjs', graph);
    });
  }

  /** Runs evaluated code: Node's `ModuleLoader.eval`, which asks the hooks for what it imports. */
  evaluate(url: string, source: string, format: string): unknown {
    const graph: Graph = new SafeMap();
    walkNow(this.#add(url, { format, source }, graph));
    return this.#evaluate(`import(${JSONStringify(url)})`, '<entry>.mjs', graph);
  }

  /** What `require` gives for an ES module with this source. */
  require(given: string, format: string, source: string): unknown {
    // By its file name, as Node does, whatever URL hooks gave it.
    const url = StringPrototypeStartsWith(given, 'file:') ? given : pathToFileURL(given).href;
    const graph: Graph = new SafeMap();
    if (!this.#has(url)) { walkNow(this.#add(url, { format, source }, graph)); }
    return this.#evaluate(`import * as ns from ${JSONStringify(url)}; ns;`, '<require-esm>.mjs', graph);
  }

  /** What the hooks of `registerHooks` say a `require` is for. */
  #resolveRequired(
    request: string,
    parentURL: string | undefined,
    resolve: Parameters<Hooks['resolve']>[4],
  ): { url: string; format: string | null | undefined; filename: string } {
    const conditions = this.#requireConditions;
    const { url, format } = resolveWithHooks(request, parentURL, undefined, conditions, (name, context) => {
      if (context.conditions !== undefined && !ArrayIsArray(context.conditions)) {
        throw new codes.ERR_INVALID_ARG_VALUE('context.conditions', context.conditions, 'expected an array');
      }
      const own = context.conditions === undefined || context.conditions === conditions;
      const found = resolve(name, own ? undefined : [...context.conditions]);
      return { __proto__: null, url: found.url ?? convertCJSFilenameToURL(found.filename), format: found.format } as ModuleResolveResult;
    });
    return { url, format, filename: convertURLToCJSFilename(url) };
  }

  /** The hooks as the CommonJS loader asks them. */
  forRequire(): Hooks {
    const conditions = this.#requireConditions;
    return {
      resolve: (request, parentURL, customized, resolving, resolve) => {
        if (parentURL === undefined && this.#asked.has(request)) {
          return { url: convertCJSFilenameToURL(request), format: undefined, filename: request };
        }
        const { asked } = this;
        if (customized && resolving && asked !== undefined) {
          let specifier = request;
          if (!StringPrototypeStartsWith(request, 'node:')) {
            const { url, filename } = this.#resolveRequired(request, parentURL, resolve);
            if (filename !== request) { specifier = url; }
          }
          const { url } = asked.resolveSync(specifier, parentURL, noAttributes());
          return { url, format: undefined, filename: convertURLToCJSFilename(url) };
        }
        if (customized) {
          // Node's `require` in a module whose source hooks of `module.register` gave.
          const attributes = noAttributes();
          let specifier = request;
          if (!isBuiltin(request)) {
            const { filename, url } = resolve(request, undefined);
            if (url === undefined && extname(filename) === '.json') { attributes.type = 'json'; }
            specifier = url ?? convertCJSFilenameToURL(filename);
          }
          const { url, format } = this.resolve(specifier, parentURL, attributes);
          const found = convertURLToCJSFilename(url);
          this.#wanted.add(found);
          return { url, format, filename: found };
        }
        return this.#resolveRequired(request, parentURL, resolve);
      },
      load: (url, format, filename) => {
        if (this.#asked.delete(filename)) {
          return { source: readFileSync(filename, 'utf8') as string, format };
        }
        if (this.#wanted.has(filename)) {
          const attributes = noAttributes();
          if (extname(filename) === '.json') { attributes.type = 'json'; }
          const result = this.#load(url, format, attributes);
          if (result.source != null) { return { format: result.format, source: textOf(result.source) }; }
        }
        return loadWithHooks(url, format, undefined, conditions, (from, context) => {
          const { format } = context;
          if (format === 'builtin') { return { source: null, format }; }
          if (format != null && !isCompiled(format)) {
            throw new codes.ERR_UNKNOWN_MODULE_FORMAT(format, from);
          }
          return { source: readFileSync(from === url ? filename : convertURLToCJSFilename(from), 'utf8') as string, format };
        }, validateLoadStrict);
      },
      customized: (filename) => this.#customized.has(filename),
      url: convertCJSFilenameToURL,
      evaluate: (url, format, source) => this.require(url, format, source),
    };
  }
}

function textOf(source: ModuleSource): string {
  return typeof source === 'string' ? source : new TextDecoder().decode(source);
}

/** `import()` of the main file: what does not compile is shown, as Node does. */
function importMainJob(load: () => unknown): Promise<unknown> {
  return importJob(() => {
    try {
      return load();
    } catch (error) {
      if ((error as { code?: unknown }).code === undefined) { decorateErrorStack(error); }
      throw error;
    }
  });
}

let hookedLoader: HookedLoader | undefined;
/** Whether `module.registerHooks` has hooks. */
let anySync = false;
let anyHooks = false;

/** Runs the program's main file, whose preloads are done, as Node's loader of ES modules does. */
export function importMain(filename: string): Promise<unknown> | undefined {
  if (anyHooks) { return (hookedLoader as HookedLoader).main(filename); }
  const url = pathToFileURL(filename).href;
  // Says so when there is none.
  if (!existsSync(filename)) { return importMainJob(() => defaultResolve(url, { conditions: [], importAttributes: noAttributes(), parentURL: undefined }, [])); }
  const format = formatOfFile(filename);
  if (!StringPrototypeStartsWith(format ?? '', 'module')) {
    const typescript = StringPrototypeEndsWith(filename, '.ts') || StringPrototypeEndsWith(filename, '.tsx');
    if (format !== undefined ||
        moduleRequests(url, typescript ? 'typescript' : '', readFileSync(filename, 'utf8') as string) === undefined) {
      return importedMain(filename, undefined);
    }
  }
  return importMainJob(() => evalCode(`import(${JSONStringify(url)})`, '<entry>.mjs'));
}

/** The same for the ES module `source` that the command line gives. */
export function evaluateMain(url: string, source: string, typescript: boolean): Promise<unknown> {
  const format = typescript ? 'module-typescript' : 'module';
  return importMainJob(() => {
    if (anyHooks) { return (hookedLoader as HookedLoader).evaluate(url, source, format); }
    noteCode(url, source);
    return evalHooked(`import(${JSONStringify(url)})`, '<entry>.mjs', [url, format, source, '0']);
  });
}

/** `module.registerHooks` has hooks, or has none left. */
export function useHooks(any: boolean): void {
  anySync = any;
  hooksChanged();
}

function hooksChanged(): void {
  anyHooks = anySync || hookedLoader?.asked !== undefined || hookedLoader?.own !== undefined;
  if (!anyHooks) {
    setHooks(undefined);
    setImportHooks(undefined);
    return;
  }
  const loader = hookedLoader ??= new HookedLoader();
  setHooks(loader.forRequire());
  setImportHooks({
    load: (specifier, attributes, parent, deferred) => loader.import(specifier, attributes, parent, deferred),
    resolve: (specifier, parentURL, moduleURL) =>
      importMetaResolve(specifier, parentURL, moduleURL, (name, parent) => loader.resolve(name, parent, noAttributes()).url),
  });
}

const emitRegisterDeprecation = getDeprecationWarningEmitter(
  'DEP0205',
  '`module.register()` is deprecated. Use `module.registerHooks()` instead.',
  undefined,
  false,
);

export interface RegisterOptions {
  parentURL?: string | URL;
  data?: unknown;
  transferList?: readonly unknown[];
}

const hooksModule = loadFor(
  ['register', '--experimental-loader', '--loader'],
  () => require('node:internal/modules/esm/hooks') as typeof import('node:internal/modules/esm/hooks'),
);

/** `module.register`. */
export function register(specifier: string | URL, parentURL?: string | URL | RegisterOptions, options?: RegisterOptions): void {
  emitRegisterDeprecation();

  if (parentURL != null && typeof parentURL === 'object' && !isURL(parentURL)) {
    options = parentURL as RegisterOptions;
    parentURL = options.parentURL;
  }
  const from = `${parentURL ?? 'data:'}`;
  if (told.__VELA_HOOKS_WORKER !== undefined) {
    // The worker does not start another one.
    registerHere(`${specifier}`, from, options?.data);
    return;
  }
  askHooks().register(`${specifier}`, from, options?.data, options?.transferList);
}

/** Node's `createModuleLoader` with `--experimental-loader`: the worker registers what it names. */
export function useLoaders(): void {
  const replaced = (string: string, from: string, to: string) => ArrayPrototypeJoin(StringPrototypeSplit(string, from), to);
  // The single quote is the delimiter for the --import flag; the others are decoded to improve readability.
  const readableURIEncode = (string: string) =>
    replaced(replaced(replaced(encodeURIComponent(string), "'", '%27'), '%22', '"'), '%2F', '/');
  process.emitWarning(
    '`--experimental-loader` may be removed in the future; instead use `register()`:\n' +
    `--import 'data:text/javascript,import { register } from "node:module"; import { pathToFileURL } from "node:url"; ${ArrayPrototypeJoin(
      ArrayPrototypeMap(
        getOptionValue('--experimental-loader') as string[],
        (loader) => `register(${readableURIEncode(JSONStringify(loader))}, pathToFileURL("./"))`,
      ),
      '; ',
    )};'`,
    'ExperimentalWarning',
  );
  askHooks().waitForLoaderHookInitialization();
}

/** The worker of hooks, which starts with the first of them. */
function askHooks(): AsyncLoaderHooksProxiedToLoaderHookWorker {
  const loader = hookedLoader ??= new HookedLoader();
  if (loader.asked === undefined) {
    loader.asked = new (hooksModule().AsyncLoaderHooksProxiedToLoaderHookWorker)();
    hooksChanged();
  }
  return loader.asked;
}

/** The hooks of this worker. */
let ownHooks: AsyncLoaderHooksOnLoaderHookWorker | undefined;

function hooksHere(loader: HookedLoader): AsyncLoaderHooksOnLoaderHookWorker {
  return ownHooks ??= new (hooksModule().AsyncLoaderHooksOnLoaderHookWorker)(loader.conditions);
}

/** Node's `AsyncLoaderHooksOnLoaderHookWorker.register`: hooks load through those before them. */
export async function registerHere(specifier: string, parentURL: string, data: unknown): Promise<void> {
  const loader = hookedLoader ??= new HookedLoader();
  const hooks = hooksHere(loader);
  let exports: unknown;
  if (loader.own === undefined) {
    const { conditions } = loader;
    const { url } = defaultResolve(specifier, { parentURL, importAttributes: undefined, conditions }, conditions);
    exports = await importFrom(url, undefined, join(process.cwd(), 'script'));
  } else {
    exports = await importJob(() => loader.import(specifier, undefined, parentURL));
  }
  const initialized = hooks.addCustomLoader(specifier, exports as object, data);
  if (hooks.customized && loader.own === undefined) {
    loader.own = hooks;
    hooksChanged();
  }
  await initialized;
}

/** What `specifier` is to a module at `parentURL`, while there are hooks: Node's `resolveSync` of the loader. */
export function resolveSync(parentURL: string, specifier: string): ModuleResolveResult {
  return (hookedLoader as HookedLoader).resolve(specifier, parentURL, noAttributes());
}

/** What the program asks this worker of hooks. */
export async function answerHooks(method: string, args: unknown[]): Promise<unknown> {
  const hooks = hooksHere(hookedLoader ??= new HookedLoader());
  switch (method) {
    case 'register':
      return registerHere(args[0] as string, args[1] as string, args[2]);
    case 'resolve':
      return hooks.resolve(args[0] as string, args[1] as string | undefined, args[2] as ImportAttributes | undefined);
    case 'load':
      return hooks.load(args[0] as string, args[1] as object);
    default:
      throw new codes.ERR_METHOD_NOT_IMPLEMENTED(method);
  }
}
