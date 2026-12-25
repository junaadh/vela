// Ported from Node.js v26.12.1, lib/internal/modules/esm/hooks.js (MIT: see
// crates/vela-node/LICENSE): the hooks of `module.register`, which run on a worker of their own.
// The code is Node's; Vela's changes are types, imports and exports, and that nothing asks the
// worker without waiting for the answer: Node 26 has code for that and does not use it.

import { deserializeError } from 'node:internal/error_serdes';
import { codes } from 'node:internal/errors';
import type {
  ImportAttributes,
  ModuleLoadContext,
  ModuleLoadResult,
  ModuleResolveContext,
  ModuleResolveResult,
} from 'node:internal/modules/customization_hooks';
import { defaultLoad, throwUnknownModuleFormat } from 'node:internal/modules/esm/load';
import { defaultResolve } from 'node:internal/modules/esm/resolve';
import { isURL, URL } from 'node:internal/url';
import { isAnyArrayBuffer, isArrayBufferView } from 'node:internal/util/types';
import { validateObject, validateString } from 'node:internal/validators';
import { InternalWorker } from 'node:internal/worker';

const {
  AtomicsLoad,
  AtomicsWait,
  Int32Array,
  ObjectAssign,
  ObjectCreate,
  ObjectDefineProperty,
  ReflectSet,
  SafeSet,
  SharedArrayBuffer,
  StringPrototypeSlice,
  StringPrototypeToUpperCase,
} = primordials;
const {
  ERR_ASYNC_LOADER_REQUEST_NEVER_SETTLED,
  ERR_INTERNAL_ASSERTION,
  ERR_INVALID_ARG_TYPE,
  ERR_INVALID_ARG_VALUE,
  ERR_INVALID_RETURN_PROPERTY_VALUE,
  ERR_INVALID_RETURN_VALUE,
  ERR_LOADER_CHAIN_INCOMPLETE,
  ERR_WORKER_UNSERIALIZABLE_ERROR,
} = codes;

/** The word of the shared memory that grows with every notification from the worker. */
export const WORKER_TO_MAIN_THREAD_NOTIFICATION = 0;
const SHARED_MEMORY_BYTE_LENGTH = 1 * 4;

type Next<Context, Result> = (arg: string, context?: Partial<Context>) => Promise<Result>;
type Hook<Context, Result> = (arg: string, context: Context, next: Next<Context, Result>) => Result | Promise<Result>;
interface Link<Context, Result> {
  fn: Hook<Context, Result>;
  url: string;
  next?: Link<Context, Result>;
}
type Initialize = (data: unknown) => unknown;

/** What a module of hooks exports. */
interface HookExports {
  globalPreload?: unknown;
  initialize?: Initialize;
  resolve?: Hook<ModuleResolveContext, ModuleResolveResult>;
  load?: Hook<ModuleLoadContext, ModuleLoadResult>;
}

interface Meta<Context> {
  chainFinished: boolean | null;
  context: Context;
  hookErrIdentifier: string;
  hookName: string;
  shortCircuited: boolean;
}

interface Validators {
  validateArgs(identifier: string, arg: unknown, context: unknown): void;
  validateOutput(identifier: string, output: unknown): void;
}

let importAssertionAlreadyWarned = false;

function emitImportAssertionWarning(): void {
  if (!importAssertionAlreadyWarned) {
    importAssertionAlreadyWarned = true;
    process.emitWarning('Use `importAttributes` instead of `importAssertions`', 'ExperimentalWarning');
  }
}

function defineImportAssertionAlias<Context extends { importAttributes?: ImportAttributes }>(context: Context): Context {
  return ObjectDefineProperty(context, 'importAssertions', {
    __proto__: null,
    configurable: true,
    get(this: Context) {
      emitImportAssertionWarning();
      return this.importAttributes;
    },
    set(this: Context, value: ImportAttributes) {
      emitImportAssertionWarning();
      return ReflectSet(this, 'importAttributes', value);
    },
  } as PropertyDescriptor);
}

/** Node's `throwIfInvalidParentURL` (internal/modules/esm/resolve). */
function throwIfInvalidParentURL(parentURL: unknown): void {
  if (parentURL === undefined) {
    return; // Main entry point, so no parent
  }
  if (typeof parentURL !== 'string' && !isURL(parentURL)) {
    throw new ERR_INVALID_ARG_TYPE('parentURL', ['string', 'URL'], parentURL);
  }
}

function validateOutput(hookErrIdentifier: string, output: unknown): void {
  if (typeof output !== 'object' || output === null) { // [2]
    throw new ERR_INVALID_RETURN_VALUE(
      'an object',
      hookErrIdentifier,
      output,
    );
  }
}

/** The hooks as the worker itself has them. */
export class AsyncLoaderHooksOnLoaderHookWorker {
  readonly #conditions: readonly string[];
  #resolve: Link<ModuleResolveContext, ModuleResolveResult>;
  #load: Link<ModuleLoadContext, ModuleLoadResult>;
  // Cache URLs we've already validated to avoid repeated validation
  readonly #validatedUrls = new SafeSet<string>();
  /** Whether there are any but Node's own. */
  customized = false;

  constructor(conditions: readonly string[]) {
    this.#conditions = conditions;
    this.#resolve = {
      fn: (specifier, context) => defaultResolve(specifier, context, conditions),
      url: 'node:internal/modules/esm/resolve',
    };
    this.#load = { fn: defaultLoad, url: 'node:internal/modules/esm/load' };
  }

  /**
   * Collect custom/user-defined module loader hook(s).
   */
  addCustomLoader(url: string, exports: HookExports, data: unknown): unknown {
    const {
      initialize,
      resolve,
      load,
    } = pluckHooks(exports);

    if (resolve) {
      this.#resolve = { fn: resolve, url, next: this.#resolve };
    }
    if (load) {
      this.#load = { fn: load, url, next: this.#load };
    }
    this.customized ||= resolve !== undefined || load !== undefined;
    return initialize?.(data);
  }

  /**
   * Resolve the location of the module.
   */
  async resolve(
    originalSpecifier: string,
    parentURL: string | undefined,
    importAttributes: ImportAttributes = ObjectCreate(null) as ImportAttributes,
  ): Promise<ModuleResolveResult> {
    throwIfInvalidParentURL(parentURL);

    const meta: Meta<ModuleResolveContext> = {
      chainFinished: null,
      context: {
        conditions: this.#conditions,
        importAttributes,
        parentURL,
      },
      hookErrIdentifier: '',
      hookName: 'resolve',
      shortCircuited: false,
    };

    const validateArgs = (hookErrIdentifier: string, suppliedSpecifier: unknown, ctx: unknown): void => {
      validateString(
        suppliedSpecifier,
        `${hookErrIdentifier} specifier`,
      ); // non-strings can be coerced to a URL string

      if (ctx) { validateObject(ctx, `${hookErrIdentifier} context`); }
    };

    const nextResolve = nextHookFactory(this.#resolve, meta, { validateArgs, validateOutput });

    const resolution = await nextResolve(originalSpecifier, defineImportAssertionAlias(meta.context));
    const { hookErrIdentifier } = meta; // Retrieve the value after all settled

    validateOutput(hookErrIdentifier, resolution);

    if (resolution?.shortCircuit === true) { meta.shortCircuited = true; }

    if (!meta.chainFinished && !meta.shortCircuited) {
      throw new ERR_LOADER_CHAIN_INCOMPLETE(hookErrIdentifier);
    }

    let resolvedImportAttributes: ImportAttributes | undefined;
    const {
      format,
      url,
    } = resolution;

    if (typeof url !== 'string') {
      // non-strings can be coerced to a URL string
      // validateString() throws a less-specific error
      throw new ERR_INVALID_RETURN_PROPERTY_VALUE(
        'a URL string',
        hookErrIdentifier,
        'url',
        url,
      );
    }

    // Avoid expensive URL instantiation for known-good URLs
    if (!this.#validatedUrls.has(url)) {
      // No need to convert to string, since the type is already validated
      if (!URL.canParse(url)) {
        throw new ERR_INVALID_RETURN_PROPERTY_VALUE(
          'a URL string',
          hookErrIdentifier,
          'url',
          url,
        );
      }

      this.#validatedUrls.add(url);
    }

    if (!('importAttributes' in resolution) && ('importAssertions' in resolution)) {
      emitImportAssertionWarning();
      resolvedImportAttributes = resolution.importAssertions as ImportAttributes | undefined;
    } else {
      resolvedImportAttributes = resolution.importAttributes;
    }

    if (
      resolvedImportAttributes != null &&
      typeof resolvedImportAttributes !== 'object'
    ) {
      throw new ERR_INVALID_RETURN_PROPERTY_VALUE(
        'an object',
        hookErrIdentifier,
        'importAttributes',
        resolvedImportAttributes,
      );
    }

    if (
      format != null &&
      typeof format !== 'string' // [2]
    ) {
      throw new ERR_INVALID_RETURN_PROPERTY_VALUE(
        'a string',
        hookErrIdentifier,
        'format',
        format,
      );
    }

    return {
      __proto__: null,
      format,
      importAttributes: resolvedImportAttributes,
      url,
    } as ModuleResolveResult;
  }

  /**
   * Provide source that is understood by one of Node's translators.
   */
  async load(url: string, context: Partial<ModuleLoadContext> = {}): Promise<ModuleLoadResult> {
    const meta: Meta<ModuleLoadContext> = {
      chainFinished: null,
      context: context as ModuleLoadContext,
      hookErrIdentifier: '',
      hookName: 'load',
      shortCircuited: false,
    };

    const validateArgs = (hookErrIdentifier: string, nextUrl: unknown, ctx: unknown): void => {
      if (typeof nextUrl !== 'string') {
        // Non-strings can be coerced to a URL string
        // validateString() throws a less-specific error
        throw new ERR_INVALID_ARG_TYPE(
          `${hookErrIdentifier} url`,
          'a URL string',
          nextUrl,
        );
      }

      // Avoid expensive URL instantiation for known-good URLs
      if (!this.#validatedUrls.has(nextUrl)) {
        // No need to convert to string, since the type is already validated
        if (!URL.canParse(nextUrl)) {
          throw new ERR_INVALID_ARG_VALUE(
            `${hookErrIdentifier} url`,
            nextUrl,
            'should be a URL string',
          );
        }

        this.#validatedUrls.add(nextUrl);
      }

      if (ctx) { validateObject(ctx, `${hookErrIdentifier} context`); }
    };

    const nextLoad = nextHookFactory(this.#load, meta, { validateArgs, validateOutput });

    const loaded = await nextLoad(url, defineImportAssertionAlias(meta.context));
    const { hookErrIdentifier } = meta; // Retrieve the value after all settled

    validateOutput(hookErrIdentifier, loaded);

    if (loaded?.shortCircuit === true) { meta.shortCircuited = true; }

    if (!meta.chainFinished && !meta.shortCircuited) {
      throw new ERR_LOADER_CHAIN_INCOMPLETE(hookErrIdentifier);
    }

    const {
      format,
      source,
    } = loaded;
    let responseURL: unknown = loaded.responseURL;

    if (responseURL === undefined) {
      responseURL = url;
    }

    let responseURLObj: URL | null | undefined;
    if (typeof responseURL === 'string') {
      responseURLObj = URL.parse(responseURL);
    }

    if (responseURLObj?.href !== responseURL) {
      throw new ERR_INVALID_RETURN_PROPERTY_VALUE(
        'undefined or a fully resolved URL string',
        hookErrIdentifier,
        'responseURL',
        responseURL,
      );
    }

    if (format == null) {
      throwUnknownModuleFormat(url, format);
    }

    if (typeof format !== 'string') { // [2]
      throw new ERR_INVALID_RETURN_PROPERTY_VALUE(
        'a string',
        hookErrIdentifier,
        'format',
        format,
      );
    }

    if (
      source != null &&
      typeof source !== 'string' &&
      !isAnyArrayBuffer(source) &&
      !isArrayBufferView(source)
    ) {
      throw new ERR_INVALID_RETURN_PROPERTY_VALUE(
        'a string, an ArrayBuffer, or a TypedArray',
        hookErrIdentifier,
        'source',
        source,
      );
    }

    return {
      __proto__: null,
      format,
      responseURL,
      source,
    } as ModuleLoadResult;
  }
}

/** What the worker answers. */
export interface WorkerMessage {
  status: 'success' | 'error' | 'exit' | 'never-settle';
  body?: unknown;
}

/**
 * There may be multiple instances of ModuleLoader, but there is only 1 Async loader hook worker.
 */
class AsyncLoaderHookWorker {
  /** Shared memory. Always use Atomics method to read or write to it. */
  readonly #lock: Int32Array;
  /** The InternalWorker instance, which lets us communicate with the loader thread. */
  readonly #worker: InternalWorker;
  /** The last notification ID received from the worker. */
  #workerNotificationLastId = 0;
  #isReady = false;

  constructor() {
    const lock = new SharedArrayBuffer(SHARED_MEMORY_BYTE_LENGTH);
    this.#lock = new Int32Array(lock);
    this.#worker = new InternalWorker({ workerData: { lock } });
    this.#worker.unref(); // ! Allows the process to eventually exit.
    this.#worker.on('exit', process.exit);
  }

  /** Sleeps until the worker responds. Vela: it is a process, and one that died says nothing. */
  #wait(): WorkerMessage {
    for (;;) {
      const gone = this.#worker.isGone();
      const response = this.#worker.receiveMessageSync();
      if (response !== undefined) {
        this.#workerNotificationLastId = AtomicsLoad(this.#lock, WORKER_TO_MAIN_THREAD_NOTIFICATION);
        return response.message as WorkerMessage;
      }
      if (gone) { process.exit(1); }
      AtomicsWait(this.#lock, WORKER_TO_MAIN_THREAD_NOTIFICATION, this.#workerNotificationLastId, 1000);
      this.#workerNotificationLastId = AtomicsLoad(this.#lock, WORKER_TO_MAIN_THREAD_NOTIFICATION);
    }
  }

  waitForWorker(): void {
    if (!this.#isReady) {
      const response = this.#wait();
      if (response.status === 'exit') {
        process.exit(response.body as number);
      }

      // ! This line catches initialization errors in the worker thread.
      this.#unwrapMessage(response);
      this.#isReady = true;
    }
  }

  /**
   * Invoke a remote method synchronously.
   */
  makeSyncRequest(method: string, transferList: readonly unknown[] | undefined, ...args: unknown[]): unknown {
    this.waitForWorker();

    // Pass work to the worker.
    this.#worker.postMessage({ __proto__: null, method, args }, transferList);

    const response = this.#wait();
    if (response.status === 'never-settle') {
      const error: Error & { details?: object } = new ERR_ASYNC_LOADER_REQUEST_NEVER_SETTLED();
      error.details = { method, args };
      throw error;
    } else if (response.status === 'exit') {
      process.exit(response.body as number);
    }
    return this.#unwrapMessage(response);
  }

  #unwrapMessage(response: WorkerMessage): unknown {
    const { status, body } = response;
    if (status === 'error') {
      if (body == null || typeof body !== 'object') { throw body; }
      const { serializationFailed, serialized } = body as { serializationFailed?: boolean; serialized?: Uint8Array };
      if (serializationFailed || serialized == null) {
        throw new ERR_WORKER_UNSERIALIZABLE_ERROR();
      }

      throw deserializeError(serialized);
    } else {
      return body;
    }
  }
}

// TODO(JakobJingleheimer): Remove this when loaders go "stable".
let globalPreloadWarningWasEmitted = false;

/**
 * A utility function to pluck the hooks from a user-defined loader.
 */
function pluckHooks({
  globalPreload,
  initialize,
  resolve,
  load,
}: HookExports): Pick<HookExports, 'initialize' | 'resolve' | 'load'> {
  const acceptedHooks = ObjectCreate(null) as Pick<HookExports, 'initialize' | 'resolve' | 'load'>;

  if (resolve) {
    acceptedHooks.resolve = resolve;
  }
  if (load) {
    acceptedHooks.load = load;
  }

  if (initialize) {
    acceptedHooks.initialize = initialize;
  } else if (globalPreload && !globalPreloadWarningWasEmitted) {
    process.emitWarning(
      '`globalPreload` has been removed; use `initialize` instead.',
      'UnsupportedWarning',
    );
    globalPreloadWarningWasEmitted = true;
  }

  return acceptedHooks;
}

/**
 * A utility function to iterate through a hook chain, track advancement in the
 * chain, and generate and supply the `next<HookName>` argument to the custom
 * hook.
 */
function nextHookFactory<Context extends object, Result extends { shortCircuit?: boolean }>(
  current: Link<Context, Result>,
  meta: Meta<Context>,
  { validateArgs, validateOutput }: Validators,
): Next<Context, Result> {
  // First, prepare the current
  const { hookName } = meta;
  const {
    fn: hook,
    url: hookFilePath,
    next,
  } = current;

  // ex 'nextResolve'
  const nextHookName = `next${
    StringPrototypeToUpperCase(hookName[0]) +
    StringPrototypeSlice(hookName, 1)
  }`;

  let nextNextHook: Next<Context, Result>;
  if (next) {
    nextNextHook = nextHookFactory(next, meta, { validateArgs, validateOutput });
  } else {
    nextNextHook = function chainAdvancedTooFar() {
      throw new ERR_INTERNAL_ASSERTION(
        `ESM custom loader '${hookName}' advanced beyond the end of the chain.`,
      );
    };
  }

  const run: Next<Context, Result> = async (arg0, context) => {
    // Update only when hook is invoked to avoid fingering the wrong filePath
    meta.hookErrIdentifier = `${hookFilePath} '${hookName}'`;

    validateArgs(`${meta.hookErrIdentifier} hook's ${nextHookName}()`, arg0, context);

    const outputErrIdentifier = `${hookFilePath} '${hookName}' hook's ${nextHookName}()`;

    // Set when next<HookName> is actually called, not just generated.
    if (!next) { meta.chainFinished = true; }

    if (context) { // `context` has already been validated, so no fancy check needed.
      ObjectAssign(meta.context, context);
    }

    const output = await hook(arg0, meta.context, nextNextHook);
    validateOutput(outputErrIdentifier, output);

    if (output?.shortCircuit === true) { meta.shortCircuited = true; }

    return output;
  };
  return ObjectDefineProperty(run, 'name', { __proto__: null, value: nextHookName } as PropertyDescriptor);
}

/** The hooks as the program's own thread has them: it asks the worker, and waits. */
export class AsyncLoaderHooksProxiedToLoaderHookWorker {
  readonly #worker = new AsyncLoaderHookWorker();

  register(originalSpecifier: string, parentURL: string, data: unknown, transferList: readonly unknown[] | undefined): void {
    this.#worker.makeSyncRequest('register', transferList, originalSpecifier, parentURL, data);
  }

  resolveSync(originalSpecifier: string, parentURL: string | undefined, importAttributes: ImportAttributes | undefined): ModuleResolveResult {
    return this.#worker.makeSyncRequest('resolve', undefined, originalSpecifier, parentURL, importAttributes) as ModuleResolveResult;
  }

  loadSync(url: string, context: Pick<ModuleLoadContext, 'format' | 'importAttributes'>): ModuleLoadResult {
    return this.#worker.makeSyncRequest('load', undefined, url, context) as ModuleLoadResult;
  }

  waitForLoaderHookInitialization(): void {
    this.#worker.waitForWorker();
  }
}
