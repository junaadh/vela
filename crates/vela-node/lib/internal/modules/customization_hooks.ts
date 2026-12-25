// Ported from Node.js v26.12.1, lib/internal/modules/customization_hooks.js (MIT: see
// crates/vela-node/LICENSE). The code is Node's; Vela's changes are types, imports and exports,
// and that the loaders are told when there are hooks: without any they do not come here.

import { codes } from 'node:internal/errors';
import { TextDecoder } from 'node:internal/encoding';
import { fileURLToPath, pathToFileURL } from 'node:internal/url';
import { debuglog, type DebugImpl } from 'node:internal/util/debuglog';
import { isAnyArrayBuffer, isArrayBufferView } from 'node:internal/util/types';
import { validateFunction } from 'node:internal/validators';
import { isBuiltin } from 'node:module';
import { isAbsolute } from 'node:path';

const {
  ArrayPrototypeFindIndex,
  ArrayPrototypeMap,
  ArrayPrototypePush,
  ArrayPrototypeSplice,
  ObjectAssign,
  ObjectDefineProperty,
  ObjectFreeze,
  StringPrototypeSlice,
  StringPrototypeStartsWith,
  Symbol,
  SymbolDispose,
} = primordials;
const { ERR_INVALID_RETURN_PROPERTY_VALUE } = codes;

let debug: DebugImpl = debuglog('module_hooks', (fn) => {
  debug = fn;
});

export type ImportAttributes = Record<string, string>;

export interface ModuleResolveResult {
  /** Resolved URL of the module. */
  url: string;
  /** Format of the module. */
  format?: string | null;
  /** Import attributes for the request. */
  importAttributes?: ImportAttributes;
  /** Whether the next hook has been skipped. */
  shortCircuit?: boolean;
}

export type ModuleSource = string | ArrayBuffer | SharedArrayBuffer | ArrayBufferView;

export interface ModuleLoadResult {
  /** Format of the loaded module. */
  format?: string | null;
  /** Source code of the module. */
  source?: ModuleSource | null;
  shortCircuit?: boolean;
  responseURL?: string;
}

type NextStep<Context, Result> = (arg: string, context?: Partial<Context>) => Result;
export type ResolveHook = (
  specifier: string, context: ModuleResolveContext, nextResolve: NextStep<ModuleResolveContext, ModuleResolveResult>,
) => ModuleResolveResult;
export type LoadHook = (
  url: string, context: ModuleLoadContext, nextLoad: NextStep<ModuleLoadContext, ModuleLoadResult>,
) => ModuleLoadResult;
export type DefaultResolve = (specifier: string, context: ModuleResolveContext) => ModuleResolveResult;
export type DefaultLoad = (url: string, context: ModuleLoadContext) => ModuleLoadResult;
type Validate<Context, Result> = (arg: string, context: Context, result: Result) => Result;

// Use arrays for better insertion and iteration performance, we don't care
// about deletion performance as much.
const resolveHooks: ModuleHooks[] = [];
const loadHooks: ModuleHooks[] = [];
const hookId = Symbol('kModuleHooksIdKey');
let nextHookId = 0;

/** Vela: the loaders ask these only while there are some. */
function hooksChanged(): void {
  const { useHooks } = require('node:internal/modules/esm/hooked_loader') as typeof import('node:internal/modules/esm/hooked_loader');
  useHooks(resolveHooks.length !== 0 || loadHooks.length !== 0);
}

class ModuleHooks {
  declare readonly resolve: ResolveHook | undefined;
  declare readonly load: LoadHook | undefined;
  declare [hookId]: symbol;

  constructor(resolve: ResolveHook | undefined, load: LoadHook | undefined) {
    // Always initialize all hooks, if it's unspecified it'll be an owned undefined.
    this[hookId] = Symbol(`module-hook-${nextHookId++}`);
    this.resolve = resolve;
    this.load = load;

    if (resolve) {
      ArrayPrototypePush(resolveHooks, this);
    }
    if (load) {
      ArrayPrototypePush(loadHooks, this);
    }

    ObjectFreeze(this);
    hooksChanged();
  }

  /**
   * Deregister the hook instance.
   */
  deregister(): void {
    const id = this[hookId];
    let index = ArrayPrototypeFindIndex(resolveHooks, (hook) => hook[hookId] === id);
    if (index !== -1) {
      ArrayPrototypeSplice(resolveHooks, index, 1);
    }
    index = ArrayPrototypeFindIndex(loadHooks, (hook) => hook[hookId] === id);
    if (index !== -1) {
      ArrayPrototypeSplice(loadHooks, index, 1);
    }
    hooksChanged();
  }
}

ObjectDefineProperty(ModuleHooks.prototype, SymbolDispose, {
  __proto__: null,
  value: ModuleHooks.prototype.deregister,
  writable: true,
  enumerable: true,
  configurable: true,
});

/** `module.registerHooks`. */
function registerHooks(hooks: { resolve?: ResolveHook; load?: LoadHook }): ModuleHooks {
  const { resolve, load } = hooks;
  if (resolve) {
    validateFunction(resolve, 'hooks.resolve');
  }
  if (load) {
    validateFunction(load, 'hooks.load');
  }
  return new ModuleHooks(resolve, load);
}

function convertCJSFilenameToURL(filename: string): string {
  if (!filename) { return filename; }
  let normalizedId = filename;
  if (StringPrototypeStartsWith(filename, 'node:')) {
    normalizedId = StringPrototypeSlice(filename, 5);
  }
  if (isBuiltin(`node:${normalizedId}`)) {
    return `node:${normalizedId}`;
  }
  // Handle the case where filename is neither a path, nor a built-in id,
  // which is possible via monkey-patching.
  if (isAbsolute(filename)) {
    return pathToFileURL(filename).href;
  }
  return filename;
}

function convertURLToCJSFilename(url: string): string {
  if (!url) { return url; }
  // Node's `BuiltinModule.normalizeRequirableId`.
  if (isBuiltin(url)) {
    const id = StringPrototypeStartsWith(url, 'node:') ? StringPrototypeSlice(url, 5) : url;
    return isBuiltin(id) ? id : url;
  }
  if (StringPrototypeStartsWith(url, 'file://')) {
    return fileURLToPath(url);
  }
  return url;
}

/**
 * Convert a list of hooks into a function that can be used to do an operation through
 * a chain of hooks. If any of the hook returns without calling the next hook, it
 * must return shortCircuit: true to stop the chain from continuing to avoid
 * forgetting to invoke the next hook by mistake.
 */
function buildHooks<Context extends object, Result extends { shortCircuit?: boolean }>(
  hooks: ((arg: string, context: Context, next: NextStep<Context, Result>) => Result)[],
  name: 'load' | 'resolve',
  defaultStep: (arg: string, context: Context) => Result,
  validate: Validate<Context, Result>,
  mergedContext: Context,
): NextStep<Context, Result> {
  let lastRunIndex = hooks.length;
  /**
   * Helper function to wrap around invocation of user hook or the default step
   * in order to fill in missing arguments or check returned results.
   * Due to the merging of the context, this must be a closure.
   * Index in the chain: the default step is 0, the last added hook is 1, and so on.
   */
  function wrapHook(index: number, run: (arg: string, context: Context) => Result): NextStep<Context, Result> {
    return function nextStep(arg0: string, context?: Partial<Context>): Result {
      lastRunIndex = index;
      if (context && context !== mergedContext) {
        ObjectAssign(mergedContext, context);
      }
      const hookResult = run(arg0, mergedContext);
      if (lastRunIndex > 0 && lastRunIndex === index && !hookResult.shortCircuit) {
        throw new ERR_INVALID_RETURN_PROPERTY_VALUE('true', name, 'shortCircuit',
                                                    hookResult.shortCircuit);
      }
      return validate(arg0, mergedContext, hookResult);
    };
  }
  let last = wrapHook(0, defaultStep);
  for (let i = 0; i < hooks.length; ++i) {
    const next = last;
    const hook = hooks[i];
    last = wrapHook(i + 1, (arg, context) => hook(arg, context, next));
  }
  return last;
}

/**
 * Validate the result returned by a chain of resolve hook.
 */
function validateResolve(_specifier: string, _context: ModuleResolveContext, result: ModuleResolveResult): ModuleResolveResult {
  const { url, format, importAttributes } = result;
  if (typeof url !== 'string') {
    throw new ERR_INVALID_RETURN_PROPERTY_VALUE(
      'a URL string',
      'resolve',
      'url',
      url,
    );
  }

  if (format && typeof format !== 'string') {
    throw new ERR_INVALID_RETURN_PROPERTY_VALUE(
      'a string',
      'resolve',
      'format',
      format,
    );
  }

  if (importAttributes && typeof importAttributes !== 'object') {
    throw new ERR_INVALID_RETURN_PROPERTY_VALUE(
      'an object',
      'resolve',
      'importAttributes',
      importAttributes,
    );
  }

  return {
    __proto__: null,
    url,
    format,
    importAttributes,
  } as ModuleResolveResult;
}

/**
 * Validate the result returned by a chain of load hook.
 */
function validateLoadStrict(url: string, context: ModuleLoadContext, result: ModuleLoadResult): ModuleLoadResult {
  validateSourceStrict(url, context, result);
  validateFormat(url, context, result);
  return result;
}

function validateLoadSloppy(url: string, context: ModuleLoadContext, result: ModuleLoadResult): ModuleLoadResult {
  validateSourcePermissive(url, context, result);
  validateFormat(url, context, result);
  return result;
}

function validateSourceStrict(url: string, _context: ModuleLoadContext, result: ModuleLoadResult): void {
  const { source, format } = result;
  // To align with module.register(), the load hooks are still invoked for
  // the builtins even though the default load step only provides null as source,
  // and any source content for builtins provided by the user hooks are ignored.
  if (!StringPrototypeStartsWith(url, 'node:') &&
    typeof result.source !== 'string' &&
      !isAnyArrayBuffer(source) &&
      !isArrayBufferView(source) &&
      format !== 'addon') {
    throw new ERR_INVALID_RETURN_PROPERTY_VALUE(
      'a string, an ArrayBuffer, or a TypedArray',
      'load',
      'source',
      source,
    );
  }
}

function validateSourcePermissive(url: string, context: ModuleLoadContext, result: ModuleLoadResult): void {
  const { source, format } = result;
  if (format === 'commonjs' && source == null) {
    // Accommodate the quirk in defaultLoad used by asynchronous loader hooks
    // which sets source to null for commonjs.
    // See: https://github.com/nodejs/node/issues/57327#issuecomment-2701382020
    return;
  }
  validateSourceStrict(url, context, result);
}

function validateFormat(_url: string, _context: ModuleLoadContext, result: ModuleLoadResult): void {
  const { format } = result;
  if (typeof format !== 'string' && format !== undefined) {
    throw new ERR_INVALID_RETURN_PROPERTY_VALUE(
      'a string',
      'load',
      'format',
      format,
    );
  }
}

class ModuleResolveContext {
  parentURL: string | undefined;
  importAttributes: ImportAttributes | undefined;
  conditions: readonly string[];

  constructor(parentURL: string | undefined, importAttributes: ImportAttributes | undefined, conditions: readonly string[]) {
    this.parentURL = parentURL;
    this.importAttributes = importAttributes;
    this.conditions = conditions;
    // TODO(joyeecheung): a field to differentiate between require and import?
  }
}

class ModuleLoadContext {
  format: string | null | undefined;
  importAttributes: ImportAttributes | undefined;
  conditions: readonly string[];
  /** One a hook gave the next step. */
  declare source?: ModuleSource | null;

  constructor(format: string | null | undefined, importAttributes: ImportAttributes | undefined, conditions: readonly string[]) {
    this.format = format;
    this.importAttributes = importAttributes;
    this.conditions = conditions;
  }
}

let decoder: TextDecoder | undefined;
/**
 * Load module source for a url, through a hooks chain if it exists.
 */
function loadWithHooks(
  url: string,
  originalFormat: string | null | undefined,
  importAttributes: ImportAttributes | undefined,
  conditions: readonly string[],
  defaultLoad: DefaultLoad,
  validateLoad: Validate<ModuleLoadContext, ModuleLoadResult>,
): ModuleLoadResult {
  debug('loadWithHooks', url, originalFormat);
  const context = new ModuleLoadContext(originalFormat, importAttributes, conditions);
  if (loadHooks.length === 0) {
    return defaultLoad(url, context);
  }

  const runner = buildHooks(ArrayPrototypeMap(loadHooks, (hook) => hook.load as LoadHook), 'load', defaultLoad, validateLoad, context);

  const result = runner(url, context);
  const { source, format } = result;
  if (!isAnyArrayBuffer(source) && !isArrayBufferView(source)) {
    return result;
  }

  switch (format) {
    // Text formats:
    case undefined:
    case 'module':
    case 'commonjs':
    case 'json':
    case 'module-typescript':
    case 'commonjs-typescript':
    case 'typescript': {
      decoder ??= new TextDecoder();
      result.source = decoder.decode(source as ArrayBufferView);
      break;
    }
    default:
      break;
  }
  return result;
}

/**
 * Resolve module request to a url, through a hooks chain if it exists.
 */
function resolveWithHooks(
  specifier: string,
  parentURL: string | undefined,
  importAttributes: ImportAttributes | undefined,
  conditions: readonly string[],
  defaultResolve: DefaultResolve,
): ModuleResolveResult {
  debug('resolveWithHooks', specifier, parentURL, importAttributes);
  const context = new ModuleResolveContext(parentURL, importAttributes, conditions);
  if (resolveHooks.length === 0) {
    return defaultResolve(specifier, context);
  }

  const runner = buildHooks(ArrayPrototypeMap(resolveHooks, (hook) => hook.resolve as ResolveHook), 'resolve', defaultResolve, validateResolve, context);

  return runner(specifier, context);
}

export type { ModuleHooks, ModuleLoadContext, ModuleResolveContext };
export {
  convertCJSFilenameToURL,
  convertURLToCJSFilename,
  loadWithHooks,
  registerHooks,
  resolveWithHooks,
  validateLoadSloppy,
  validateLoadStrict,
};
