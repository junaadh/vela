// What of Node.js v26.12.1's lib/internal/modules/esm/loader.js, module_job.js and translators.js
// (MIT: see crates/vela-node/LICENSE) `module.registerHooks` and preloads need. Without hooks
// Vela's compiler and its runtime loader walk the modules. With hooks the graph of an `import`
// is walked here, in Node's order, and the compiler is given every module's source and what its
// imports resolved to.

import { codes } from 'node:internal/errors';
import { type Hooks, importedMain, setHooks } from 'node:internal/modules/cjs/loader';
import {
  convertCJSFilenameToURL,
  convertURLToCJSFilename,
  type ImportAttributes,
  loadWithHooks,
  type ModuleLoadResult,
  type ModuleResolveResult,
  resolveWithHooks,
  validateLoadSloppy,
  validateLoadStrict,
} from 'node:internal/modules/customization_hooks';
import { formatOfFile } from 'node:internal/modules/esm/get_format';
import { defaultLoadSync, throwUnknownModuleFormat } from 'node:internal/modules/esm/load';
import { defaultResolve } from 'node:internal/modules/esm/resolve';
import { getOptionValue } from 'node:internal/options';
import { pathToFileURL } from 'node:internal/url';
import { readFileSync } from 'node:fs';
import { isBuiltin } from 'node:module';
import { isAbsolute } from 'node:path';
import { evalCode, evalHooked, hasModule, moduleRequests } from 'vela:eval';

const {
  ArrayIsArray,
  ArrayPrototypePush,
  JSONStringify,
  ObjectCreate,
  ObjectFreeze,
  SafeMap,
  SafeSet,
  StringPrototypeEndsWith,
  StringPrototypeStartsWith,
} = primordials;
const { importJob, isModuleLinked, moduleJob, setImportHooks } = internalBinding('contextify');
const { decorateErrorStack } = internalBinding('util');

function noAttributes(): ImportAttributes {
  return ObjectCreate(null) as ImportAttributes;
}

/** The formats the compiler takes: text it can read. */
function isCompiled(format: string): boolean {
  return format === 'module' || format === 'commonjs' || format === 'json' || format === 'module-typescript' ||
    format === 'commonjs-typescript' || format === 'typescript';
}

/** A module as the compiler takes it: URL, format, source, and each specifier with its URL. */
interface LinkedModule {
  url: string;
  format: string;
  source: string;
  imports: string[];
}
type Graph = InstanceType<typeof SafeMap<string, LinkedModule>>;

/** The loads of `import` and `require` while there are hooks. */
class HookedLoader {
  readonly #conditions: readonly string[];
  readonly #requireConditions: readonly string[];
  /** What was loaded so far, by URL: a module is loaded once. */
  readonly #loaded = new SafeSet<string>();

  constructor() {
    const user = getOptionValue('--conditions') as string[];
    const addons = getOptionValue('--no-addons') ? [] : ['node-addons'];
    const sync = getOptionValue('--require-module') ? ['module-sync'] : [];
    this.#conditions = ObjectFreeze(['node', 'import', ...sync, ...addons, ...user]);
    this.#requireConditions = ObjectFreeze(['require', 'node', ...addons, ...user, ...sync]);
  }

  resolve(specifier: string, parentURL: string | undefined, attributes: ImportAttributes): ModuleResolveResult {
    return resolveWithHooks(specifier, parentURL, attributes, this.#conditions,
                            (name, context) => defaultResolve(name, context, this.#conditions));
  }

  #has(url: string): boolean {
    return this.#loaded.has(url) || isModuleLinked(url) || hasModule(url);
  }

  /** Loads the module at `url` and, depth first, what it imports, unless it is there. */
  #link(url: string, format: string | null | undefined, attributes: ImportAttributes, graph: Graph): void {
    if (this.#has(url)) { return; }
    const result = loadWithHooks(url, format, attributes, this.#conditions, defaultLoadSync, validateLoadSloppy);
    if (result.format === 'builtin') {
      if (!isBuiltin(url)) { throw new codes.ERR_UNKNOWN_BUILTIN_MODULE(url); }
      this.#loaded.add(url);
      return;
    }
    this.#add(url, result, graph);
  }

  #add(url: string, result: ModuleLoadResult, graph: Graph): void {
    const { format } = result;
    if (format == null || !isCompiled(format)) { throwUnknownModuleFormat(url, format); }
    // A CommonJS module without a source is one the file has.
    const source = result.source == null ? readFileSync(convertURLToCJSFilename(url), 'utf8') as string : `${result.source}`;
    const imports: string[] = [];
    this.#loaded.add(url);
    graph.set(url, { url, format, source, imports });
    const requests = moduleRequests(url, format, source);
    if (requests === undefined) { return; }
    for (let i = 0; i < requests.length; i += 2) {
      const attributes = noAttributes();
      if (requests[i + 1] !== '') { attributes.type = requests[i + 1]; }
      const found = this.resolve(requests[i], url, attributes);
      ArrayPrototypePush(imports, requests[i], found.url);
      this.#link(found.url, found.format, found.importAttributes ?? attributes, graph);
    }
  }

  /** Runs `code`, which asks for a module that `walk` loads. `name`: what the compiler knows it by. */
  #evaluate(code: string, name: string, walk: (graph: Graph) => void): unknown {
    const graph: Graph = new SafeMap();
    try {
      walk(graph);
      const given: string[] = [];
      for (const { 1: module } of graph) {
        ArrayPrototypePush(given, module.url, module.format, module.source, `${module.imports.length / 2}`);
        for (let i = 0; i < module.imports.length; i++) { ArrayPrototypePush(given, module.imports[i]); }
      }
      return evalHooked(code, name, given);
    } catch (error) {
      // What did not compile is not there: another `import` starts again.
      for (const { 0: url } of graph) { this.#loaded.delete(url); }
      throw error;
    }
  }

  /** The job of `import(specifier)` in `parent`, a file or a module's URL. */
  import(specifier: string, attributes: ImportAttributes | undefined, parent: string): unknown {
    const wanted = attributes ?? noAttributes();
    const parentURL = isAbsolute(parent) ? pathToFileURL(parent).href : parent;
    const { url, format, importAttributes } = this.resolve(specifier, parentURL, wanted);
    const known = moduleJob(url);
    if (known !== undefined) { return known; }
    return this.#evaluate(`import(${JSONStringify(url)})`, '<import>.mjs',
                          (graph) => this.#link(url, format, importAttributes ?? wanted, graph));
  }

  /** Imports the main file. A CommonJS one is run with `require`'s hooks, as Node does. */
  main(filename: string): Promise<unknown> | undefined {
    const attributes = noAttributes();
    const found = this.resolve(pathToFileURL(filename).href, undefined, attributes);
    const { url } = found;
    const result = loadWithHooks(url, found.format, found.importAttributes ?? attributes, this.#conditions,
                                 defaultLoadSync, validateLoadSloppy);
    const { format, source } = result;
    if (format === 'commonjs' || format === 'commonjs-typescript') {
      return importedMain(convertURLToCJSFilename(url), { url, format, source: source == null ? undefined : `${source}` });
    }
    return importMainJob(() => this.#evaluate(`import(${JSONStringify(url)})`, '<entry>.mjs', (graph) => this.#add(url, result, graph)));
  }

  /** What `require` gives for an ES module with this source. */
  require(given: string, format: string, source: string): unknown {
    // By its file name, as Node does, whatever URL hooks gave it.
    const url = StringPrototypeStartsWith(given, 'file:') ? given : pathToFileURL(given).href;
    return this.#evaluate(`import * as ns from ${JSONStringify(url)}; ns;`, '<require-esm>.mjs',
                          (graph) => {
                            if (!this.#has(url)) { this.#add(url, { format, source }, graph); }
                          });
  }

  /** The hooks as the CommonJS loader asks them. */
  forRequire(): Hooks {
    const conditions = this.#requireConditions;
    return {
      resolve(request, parentURL, resolve) {
        const { url, format } = resolveWithHooks(request, parentURL, undefined, conditions, (name, context) => {
          if (context.conditions !== undefined && !ArrayIsArray(context.conditions)) {
            throw new codes.ERR_INVALID_ARG_VALUE('context.conditions', context.conditions, 'expected an array');
          }
          const own = context.conditions === undefined || context.conditions === conditions;
          const found = resolve(name, own ? undefined : [...context.conditions]);
          return { __proto__: null, url: found.url ?? convertCJSFilenameToURL(found.filename), format: found.format } as ModuleResolveResult;
        });
        return { url, format, filename: convertURLToCJSFilename(url) };
      },
      load(url, format, filename) {
        return loadWithHooks(url, format, undefined, conditions, (from, context) => {
          const { format } = context;
          if (format === 'builtin') { return { source: null, format }; }
          if (format != null && !isCompiled(format)) {
            throw new codes.ERR_UNKNOWN_MODULE_FORMAT(format, from);
          }
          return { source: readFileSync(from === url ? filename : convertURLToCJSFilename(from), 'utf8') as string, format };
        }, validateLoadStrict);
      },
      url: convertCJSFilenameToURL,
      evaluate: (url, format, source) => this.require(url, format, source),
    };
  }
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
let anyHooks = false;

/** Runs the program's main file, whose preloads are done, as Node's loader of ES modules does. */
export function importMain(filename: string): Promise<unknown> | undefined {
  if (anyHooks) { return (hookedLoader as HookedLoader).main(filename); }
  const format = formatOfFile(filename);
  const url = pathToFileURL(filename).href;
  if (!StringPrototypeStartsWith(format ?? '', 'module')) {
    const typescript = StringPrototypeEndsWith(filename, '.ts') || StringPrototypeEndsWith(filename, '.tsx');
    if (format !== undefined ||
        moduleRequests(url, typescript ? 'typescript' : '', readFileSync(filename, 'utf8') as string) === undefined) {
      return importedMain(filename, undefined);
    }
  }
  return importMainJob(() => evalCode(`import(${JSONStringify(url)})`, '<entry>.mjs'));
}

/** `module.registerHooks` has hooks, or has none left. */
export function useHooks(any: boolean): void {
  anyHooks = any;
  if (!any) {
    setHooks(undefined);
    setImportHooks(undefined);
    return;
  }
  const loader = hookedLoader ??= new HookedLoader();
  setHooks(loader.forRequire());
  setImportHooks({
    load: (specifier, attributes, parent) => loader.import(specifier, attributes, parent),
    resolve(specifier, parent) {
      try {
        return loader.resolve(specifier, parent, noAttributes()).url;
      } catch (error) {
        const { code, url } = error as { code?: string; url?: string };
        if (url && (code === 'ERR_UNSUPPORTED_DIR_IMPORT' || code === 'ERR_MODULE_NOT_FOUND')) { return url; }
        throw error;
      }
    },
  });
}
