// Node's `module_wrap` binding (src/module_wrap.cc) for the modules of `vm`: V8's module records,
// which are linked by hand. Each is compiled with all it imports once that is linked, by the
// way hooked modules go (vela-front's hooked.rs), under a URL of its own.

import { cacheKey } from 'vela:eval';
import { Buffer } from 'node:buffer';
import { initializeImportMetaObject } from 'node:internal/modules/esm/utils';

const {
  ArrayPrototypePush,
  Error,
  FunctionPrototypeCall,
  JSONStringify,
  ObjectCreate,
  ObjectFreeze,
  PromisePrototypeThen,
  SafeMap,
  SafeSet,
  SafeWeakMap,
  ReferenceError,
  Symbol,
  SyntaxError,
  TypeError,
} = primordials;

const {
  evaluateVmModules,
  importOptionId,
  linkVmModules,
  moduleFailure,
  runInRealm,
  setVmModuleHooks,
  vmModule,
} = internalBinding('contextify');
const { privateSymbols: { host_defined_option_symbol } } = internalBinding('util');

export const kUninstantiated = 0;
export const kInstantiating = 1;
export const kInstantiated = 2;
export const kEvaluating = 3;
export const kEvaluated = 4;
export const kErrored = 5;
export const kSourcePhase = 1;
export const kEvaluationPhase = 2;

export interface ModuleRequest {
  specifier: string;
  attributes: Record<string, string>;
  phase: number;
}

/** Those the compiler tells of, by host defined option. */
const wraps = new SafeWeakMap<symbol, { cells?: object; link: (namespace: object, init: () => unknown) => void }>();
setVmModuleHooks({
  initializeImportMeta(option, meta) {
    const cells = wraps.get(option)?.cells;
    if (cells !== undefined) {
      (meta as { cells: object }).cells = cells;
    } else {
      initializeImportMetaObject(option, meta);
    }
  },
  linked: (option, namespace, init) => wraps.get(option)?.link(namespace, init),
});

let places = 0;

export class ModuleWrap {
  readonly url: string;
  /** Node's `host_defined_option_symbol`. */
  readonly [key: symbol]: symbol;
  /** What the compiler has it by. */
  readonly #place: string;
  readonly #option: symbol;
  readonly #context: object | undefined;
  readonly #source: string;
  readonly #line: number = 0;
  readonly #column: number = 0;
  readonly #requests: ModuleRequest[] = [];
  #awaits = false;
  #linked: ModuleWrap[] | undefined;
  #status = kUninstantiated;
  /** Once it is compiled: one that is synthetic is when something imports it. */
  #namespace: object | undefined;
  #init: (() => unknown) | undefined;
  /** It ran to its end, and so did all it imports. */
  #done = false;
  #evaluation: Promise<undefined> | undefined;
  /** Of a synthetic one: what is run to evaluate it, its exports, and what sets each once it is compiled. */
  readonly #steps: (() => unknown) | undefined;
  readonly #values: Record<string, unknown> | undefined;
  #cells: Record<string, (value: unknown) => void> | undefined;

  /** `source`: the code, then its line and column; else the names of what it exports, and what runs when it is evaluated. */
  constructor(
    url: string, context: object | undefined, source: string | string[], lineOffset: number | (() => unknown),
    columnOffset?: number, cachedData?: ArrayBufferView,
  ) {
    this.url = url;
    this.#context = context;
    this.#place = `vm:${places++}`;
    const option = Symbol(url);
    this.#option = option;
    (this as { [key: symbol]: symbol })[host_defined_option_symbol] = option;
    const link = (namespace: object, init: () => unknown): void => {
      this.#namespace = namespace;
      this.#init = init;
    };
    if (typeof source === 'string') {
      this.#source = source;
      this.#line = lineOffset as number;
      this.#column = columnOffset ?? 0;
      wraps.set(option, { link });
      this.#compile(cachedData);
      return;
    }
    // V8's synthetic module: what it exports can be set once it is linked, before it is evaluated.
    // So its code, which makes the bindings, runs as it is linked.
    const values = ObjectCreate(null) as Record<string, unknown>;
    const cells = ObjectCreate(null) as Record<string, (value: unknown) => void>;
    let text = 'const cells = import.meta.cells;';
    for (let i = 0; i < source.length; i++) {
      const name = JSONStringify(source[i]);
      text += ` let $${i}; export { $${i} as ${name} }; cells[${name}] = (value) => { $${i} = value; };`;
      values[source[i]] = undefined;
    }
    this.#source = text;
    this.#steps = lineOffset as () => unknown;
    this.#values = values;
    this.#linked = [];
    wraps.set(option, { cells, link: (namespace, init) => {
      link(namespace, init);
      runInRealm(init, this.#context);
      for (const name in values) { cells[name](values[name]); }
      this.#cells = cells;
    } });
  }

  #compile(cachedData: ArrayBufferView | undefined): void {
    const told = vmModule(this.#source, this.url, this.#line, this.#column, this.#context);
    if (cachedData !== undefined &&
        !Buffer.from(cachedData.buffer, cachedData.byteOffset, cachedData.byteLength).equals(this.createCachedData())) {
      throw coded(new Error('cachedData buffer was rejected'), 'ERR_VM_MODULE_CACHED_DATA_REJECTED');
    }
    this.#awaits = told[0] !== '';
    for (let i = 1; i < told.length;) {
      const specifier = told[i++];
      const phase = told[i++] === 'source' ? kSourcePhase : kEvaluationPhase;
      const attributes = ObjectCreate(null) as Record<string, string>;
      for (let count = +told[i++]; count > 0; count--) { attributes[told[i++]] = told[i++]; }
      ArrayPrototypePush(this.#requests, { specifier, attributes: ObjectFreeze(attributes), phase });
    }
  }

  getModuleRequests(): ModuleRequest[] {
    return this.#requests;
  }

  get hasTopLevelAwait(): boolean {
    return this.#awaits;
  }

  get hasAsyncGraph(): boolean {
    let found = false;
    this.#visit(() => found, (module) => { found ||= module.#awaits; });
    return found;
  }

  /** Calls `each` with all this module imports, and with itself last. What is `known`, and what that imports, is left out. */
  #visit(known: (module: ModuleWrap) => boolean, each: (module: ModuleWrap) => void, seen = new SafeSet<ModuleWrap>()): void {
    seen.add(this);
    const linked = this.#linked;
    if (linked !== undefined) {
      for (let i = 0; i < linked.length; i++) {
        if (!seen.has(linked[i]) && !known(linked[i])) { linked[i].#visit(known, each, seen); }
      }
    }
    each(this);
  }

  /** As many as it asks for, in that order. */
  link(modules: ModuleWrap[]): void {
    for (let i = 0; i < modules.length; i++) {
      for (let j = 0; j < i; j++) {
        if (modules[i] !== modules[j] && sameRequest(this.#requests[i], this.#requests[j])) {
          const key = this.#requests[i].specifier;
          const message = `Module request 'ModuleCacheKey("${key}")' at index ${i} must be linked to the same module requested at index ${j}`;
          throw coded(new TypeError(message), 'ERR_MODULE_LINK_MISMATCH');
        }
      }
    }
    this.#linked = modules;
  }

  instantiate(): void {
    if (this.#steps !== undefined) {
      this.#status = kInstantiated;
    } else if (this.#namespace === undefined) {
      if (this.#linked === undefined) { throw coded(new Error('module is not linked'), 'ERR_VM_MODULE_LINK_FAILURE'); }
      this.#makeAll();
    }
  }

  /** Has the compiler link it with all it imports. */
  #makeAll(): void {
    const given: string[] = [];
    const modules: ModuleWrap[] = [];
    this.#visit((module) => module.#namespace !== undefined, (module) => {
      ArrayPrototypePush(modules, module);
      const linked = module.#linked ?? [];
      const requests = module.#requests;
      if (linked.length < requests.length) {
        const message = `request for '${requests[0].specifier}' can not be resolved on module '${module.url}' that is not linked`;
        throw coded(new Error(message), 'ERR_VM_MODULE_LINK_FAILURE');
      }
      ArrayPrototypePush(given, module.#place, module.url, `${importOptionId(module.#option)}`,
                         `${module.#line}`, `${module.#column}`, module.#source, `${linked.length}`);
      for (let i = 0; i < linked.length; i++) {
        if (requests[i].phase === kSourcePhase) { linked[i].getModuleSourceObject(); }
        // As hooked.rs names it.
        ArrayPrototypePush(given, `${requests[i].specifier}\0request:${i}`, linked[i].#place);
      }
    });
    linkVmModules(given, this.#context);
    for (let i = 0; i < modules.length; i++) {
      if (modules[i].#status === kUninstantiated) { modules[i].#status = kInstantiated; }
    }
  }

  /** What `import source` gives: text has none. */
  getModuleSourceObject(): never {
    throw coded(new SyntaxError(`Source phase import object is not defined for module '${this.url}'`), 'ERR_SOURCE_PHASE_NOT_DEFINED');
  }

  getStatus(): number {
    return this.#status !== kUninstantiated && moduleFailure(this.#place) !== undefined ? kErrored : this.#status;
  }

  getError(): unknown {
    return moduleFailure(this.#place)?.[0];
  }

  getNamespace(): object {
    if (this.#status === kUninstantiated) {
      throw coded(new Error('cannot get namespace, module has not been instantiated'), 'ERR_MODULE_NOT_INSTANTIATED');
    }
    if (this.#namespace === undefined) { this.#makeAll(); }
    return this.#namespace as object;
  }

  #run(): unknown {
    this.#status = kEvaluating;
    let result: unknown;
    try {
      result = this.#steps === undefined ? runInRealm(this.#init as () => unknown, this.#context) : FunctionPrototypeCall(this.#steps, this);
    } finally {
      this.#status = kEvaluated;
    }
    if (this.#awaits) {
      PromisePrototypeThen(result as Promise<unknown>, () => { this.#done = true; }, () => {});
    } else {
      this.#done = true;
    }
    return result;
  }

  /** `timeout` -1: none. */
  evaluate(timeout: number, breakOnSigint: boolean): Promise<undefined> {
    const inits: (() => unknown)[] = [];
    const awaits: boolean[] = [];
    const urls: string[] = [];
    const dependencies: number[][] = [];
    if (this.#evaluation === undefined) {
      const at = new SafeMap<ModuleWrap, number>();
      const modules: ModuleWrap[] = [];
      this.#visit((module) => module.#done, (module) => {
        at.set(module, modules.length);
        ArrayPrototypePush(modules, module);
        ArrayPrototypePush(inits, () => module.#run());
        ArrayPrototypePush(awaits, module.#awaits);
        ArrayPrototypePush(urls, module.#place);
      });
      for (let i = 0; i < modules.length; i++) {
        const own: number[] = [];
        const linked = modules[i].#linked ?? [];
        for (let j = 0; j < linked.length; j++) {
          const place = at.get(linked[j]);
          if (place !== undefined) { ArrayPrototypePush(own, place); }
        }
        ArrayPrototypePush(dependencies, own);
      }
    }
    const evaluation = evaluateVmModules(inits, awaits, dependencies, urls, this.#context, timeout, breakOnSigint);
    if (evaluation === undefined) { return this.#evaluation as Promise<undefined>; }
    this.#evaluation = evaluation;
    // What waits for a module that awaits has not begun, and V8 calls it evaluated.
    if (moduleFailure(this.#place) === undefined) {
      this.#visit((module) => module.#status === kEvaluated, (module) => { module.#status = kEvaluated; });
    }
    return evaluation;
  }

  setExport(name: string, value: unknown): void {
    const values = this.#values as Record<string, unknown>;
    if (!(name in values)) { throw new ReferenceError(`Export '${name}' is not defined in module`); }
    values[name] = value;
    this.#cells?.[name](value);
  }

  createCachedData(): Buffer {
    return Buffer.from(cacheKey(undefined, this.#source), 'hex');
  }
}

/** An error as Node's C++ makes it, whose stack does not show the code. */
function coded<T extends Error>(error: T, code: string): T {
  (error as T & { code: string }).code = code;
  return error;
}

/** One specifier with the same attributes, in whatever phase, is one module. */
function sameRequest(one: ModuleRequest, other: ModuleRequest): boolean {
  return one.specifier === other.specifier && JSONStringify(one.attributes) === JSONStringify(other.attributes);
}
