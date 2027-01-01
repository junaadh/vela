// Node's typings/internalBinding/contextify.d.ts, for what crates/vela-front/src/builtins/bindings.ts gives.

interface MemoryUse {
  jsMemoryEstimate: number;
  jsMemoryRange: [number, number];
}

export interface MemoryMeasurement {
  total: MemoryUse;
  WebAssembly: { code: number; metadata: number };
  current?: MemoryUse;
  other?: MemoryUse[];
}

export interface CachedData {
  cachedDataRejected?: boolean;
  cachedDataProduced?: boolean;
  cachedData?: Buffer;
}

/** A compiled script, which knows no context. */
export interface ContextifyScript extends CachedData {
  sourceURL: string | undefined;
  sourceMapURL: string | undefined;
  createCachedData(): Buffer;
  /** `context` null: the main one. `timeout` -1: none. */
  runInContext(
    context: object | null, timeout: number, displayErrors: boolean, breakOnSigint: boolean, breakOnFirstLine: boolean,
  ): unknown;
}

export interface CompiledFunction extends CachedData {
  function: CachedData & ((...args: unknown[]) => unknown);
  sourceURL: string | undefined;
  sourceMapURL: string | undefined;
}

export interface ScriptHost {
  compileScript: typeof import('vela:eval').compileScript;
  runScript: typeof import('vela:eval').runScript;
  compileFunction: typeof import('vela:eval').compileFunction;
  vmModule: typeof import('vela:eval').vmModule;
  linkVmModules: typeof import('vela:eval').linkVmModules;
  runInRealm: typeof import('vela:eval').runInRealm;
  cacheKey(script: number | undefined, code: string | undefined): Buffer;
}

export type ImportCallback = (
  option: symbol, specifier: string, phase: number, attributes: Record<string, string>, referrerName: string,
) => unknown;

type RequireTracer = (id: string, parentFilename: string | undefined, load: () => unknown) => unknown;

export interface ContextifyBinding {
  startSigintWatchdog(): boolean;
  stopSigintWatchdog(): boolean;
  /** Bootstrap gives what compiles and runs scripts. */
  setHost(host: ScriptHost): void;
  ContextifyScript: new (
    code: string, filename: string, lineOffset: number, columnOffset: number, cachedData: ArrayBufferView | undefined,
    produceCachedData: boolean, parsingContext: object | undefined, hostDefinedOptionId: symbol,
  ) => ContextifyScript;
  compileFunction(
    code: string, filename: string, lineOffset: number, columnOffset: number, cachedData: ArrayBufferView | undefined,
    produceCachedData: boolean, parsingContext: object | undefined, contextExtensions: (object | null)[],
    params: string[] | undefined, hostDefinedOptionId: symbol,
  ): CompiledFunction;
  /** `object` is the global object of a `vm` context from here on; a new one for `vm_context_no_contextify`. */
  makeContext(
    object: object | symbol, name: string, origin: string | undefined, strings: boolean, wasm: boolean,
    ownMicrotaskQueue: boolean, hostDefinedOptionId: symbol,
  ): Record<string, unknown>;
  isContext(object: object): boolean;
  /** Gives the context of `object` its `gc`. */
  setContextGC(object: object, gc: unknown): void;
  readonly constants: {
    readonly measureMemory: {
      readonly mode: { readonly SUMMARY: number; readonly DETAILED: number };
      readonly execution: { readonly DEFAULT: number; readonly EAGER: number };
    };
  };
  /** Node's, of its module_wrap binding: what `import()` in code of `vm` asks. */
  setImportModuleDynamicallyCallback(callback: ImportCallback): void;
  /** What `import()` and `import.meta.resolve` ask while `module.registerHooks` has hooks. */
  setImportHooks(hooks: {
    load(specifier: string, attributes: Record<string, string> | undefined, parent: string, deferred: boolean): unknown;
    resolve(specifier: unknown, parentURL: unknown, moduleURL: string): string;
  } | undefined): void;
  /** Modules that load from here on have no `import.meta.resolve`. */
  disallowMetaResolve(): void;
  /** What the `module.require` tracing channel puts around every `require`. */
  setRequireTracer(tracer: RequireTracer): void;
  requireTracer(): RequireTracer | undefined;
  /** What the `module.import` tracing channel puts around every `import()`. */
  setImportTracer(tracer: (specifier: unknown, parent: string, run: () => Promise<unknown>) => Promise<unknown>): void;
  /** The number the compiler knows a host defined option by. */
  importOptionId(option: symbol): number;
  /** What `vm` does for its modules, by their host defined options. */
  setVmModuleHooks(hooks: {
    initializeImportMeta(option: symbol, meta: object): void;
    /** `init` runs it: a promise when it awaits at its top level. */
    linked(option: symbol, namespace: object, init: () => unknown): void;
  }): void;
  /** As in `vela:eval`, in a context. */
  vmModule(code: string, name: string, line: number, column: number, context: object | undefined): string[];
  linkVmModules(given: string[], context: object | undefined): void;
  runInRealm(run: () => unknown, context: object | undefined): unknown;
  /**
   * Runs modules in evaluation order: the promise of the last one's end. Of each what runs it, whether it
   * awaits, the places of what it imports, and its URL. `timeout` -1: none. Without any, only what waits in
   * the context's own microtask queue runs.
   */
  evaluateVmModules(
    inits: (() => unknown)[], awaits: boolean[], dependencies: number[][], urls: string[],
    context: object | undefined, timeout: number, sigint: boolean,
  ): Promise<undefined> | undefined;
  /** What the module of this URL threw, in an array of one. */
  moduleFailure(url: string): [unknown] | undefined;
  /** What `import()` of this URL gave before. */
  moduleJob(url: string): unknown;
  /** Whether the graph of an `import()`, or `require`, had this module. */
  isModuleLinked(url: string): boolean;
  /** Runs the job `load` finds, as `import()` does. */
  importJob(load: () => unknown): Promise<unknown>;
  /** `import(specifier)` as in the file `parent`. */
  importFrom(specifier: string, attributes: object | undefined, parent: string): Promise<unknown>;
  /** Throws an `EvalError` where the running code may not make functions from strings. */
  checkStrings(): void;
  /** `--disallow-code-generation-from-strings`: the main context makes none from here on. */
  disallowStrings(): void;
  /** Whether the running code may compile WebAssembly. */
  allowsWasm(): boolean;
}
