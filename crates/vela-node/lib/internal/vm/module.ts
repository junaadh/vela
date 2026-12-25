// Ported from Node.js v26.12.1, lib/internal/vm/module.js (MIT: see crates/vela-node/LICENSE).

import assert from 'node:internal/assert';
import { codes } from 'node:internal/errors';
import { registerModule, type ImportModuleDynamicallyCallback, type InitializeImportMetaCallback } from 'node:internal/modules/esm/utils';
import {
  kErrored,
  kEvaluated,
  kEvaluating,
  kEvaluationPhase,
  kInstantiated,
  kInstantiating,
  kSourcePhase,
  kUninstantiated,
  ModuleWrap,
} from 'node:internal/modules/module_wrap';
import { customInspectSymbol, emitExperimentalWarning, getConstructorOf, kEmptyObject } from 'node:internal/util';
import { inspect, type InspectOptions } from 'node:internal/util/inspect';
import { isModuleNamespaceObject } from 'node:internal/util/types';
import {
  validateArray,
  validateBoolean,
  validateBuffer,
  validateFunction,
  validateInt32,
  validateObject,
  validateString,
  validateThisInternalField,
  validateUint32,
} from 'node:internal/validators';
import type { ImportModuleDynamically } from 'node:internal/vm';

const {
  Array,
  ArrayIsArray,
  ArrayPrototypeForEach,
  ArrayPrototypeIndexOf,
  ArrayPrototypeMap,
  ArrayPrototypeSome,
  FunctionPrototypeCall,
  ObjectDefineProperty,
  ObjectFreeze,
  ObjectGetPrototypeOf,
  ObjectPrototypeHasOwnProperty,
  ObjectSetPrototypeOf,
  PromisePrototypeThen,
  PromiseReject,
  PromiseResolve,
  ReflectApply,
  SafePromiseAllReturnArrayLike,
  Symbol,
  SymbolToStringTag,
  TypeError,
} = primordials;

const { isContext } = internalBinding('contextify');

const {
  ERR_INVALID_ARG_TYPE,
  ERR_INVALID_ARG_VALUE,
  ERR_MODULE_LINK_MISMATCH,
  ERR_VM_MODULE_ALREADY_LINKED,
  ERR_VM_MODULE_CANNOT_CREATE_CACHED_DATA,
  ERR_VM_MODULE_DIFFERENT_CONTEXT,
  ERR_VM_MODULE_LINK_FAILURE,
  ERR_VM_MODULE_NOT_MODULE,
  ERR_VM_MODULE_STATUS,
} = codes;

type Status = 'unlinked' | 'linking' | 'linked' | 'evaluating' | 'evaluated' | 'errored';

const STATUS_MAP: { __proto__: null; [status: number]: Status } = {
  __proto__: null,
  [kUninstantiated]: 'unlinked',
  [kInstantiating]: 'linking',
  [kInstantiated]: 'linked',
  [kEvaluating]: 'evaluating',
  [kEvaluated]: 'evaluated',
  [kErrored]: 'errored',
};

const PHASE_MAP: { __proto__: null; [phase: number]: string } = {
  __proto__: null,
  [kSourcePhase]: 'source',
  [kEvaluationPhase]: 'evaluation',
};

let globalModuleId = 0;
const defaultModuleName = 'vm:module';

const kWrap: unique symbol = Symbol('kWrap') as typeof kWrap;
const kContext: unique symbol = Symbol('kContext') as typeof kContext;
const kPerContextModuleId: unique symbol = Symbol('kPerContextModuleId') as typeof kPerContextModuleId;
const kLink: unique symbol = Symbol('kLink') as typeof kLink;

interface VmContext {
  [kPerContextModuleId]?: number;
}

interface ModuleOptions {
  context?: VmContext;
  identifier?: string;
  sourceText?: string;
  lineOffset?: number;
  columnOffset?: number;
  cachedData?: ArrayBufferView;
  syntheticExportNames?: string[];
  syntheticEvaluationSteps?: () => unknown;
}

interface SourceTextModuleOptions {
  lineOffset?: number;
  columnOffset?: number;
  initializeImportMeta?: InitializeImportMetaCallback;
  importModuleDynamically?: Exclude<ImportModuleDynamically, symbol>;
  context?: VmContext;
  identifier?: string;
  cachedData?: ArrayBufferView;
}

type Linker = (
  specifier: string, referencingModule: Module, extra: { attributes: Record<string, string>; assert: Record<string, string> },
) => unknown;

interface Request {
  specifier: string;
  attributes: Record<string, string>;
  phase: string;
}

function isModule(object: unknown): object is Module {
  if (typeof object !== 'object' || object === null || !ObjectPrototypeHasOwnProperty(object, kWrap)) {
    return false;
  }
  return true;
}

function phaseEnumToPhaseName(phase: number): string {
  const phaseName = PHASE_MAP[phase];
  assert(phaseName !== undefined, `Invalid phase value: ${phase}`);
  return phaseName;
}

class Module {
  [kWrap]: ModuleWrap;
  [kContext]: VmContext | undefined;

  constructor(options: ModuleOptions) {
    emitExperimentalWarning('VM Modules');

    if (new.target === Module) {
      throw new TypeError('Module is not a constructor');
    }

    const {
      context,
      sourceText,
      syntheticExportNames,
      syntheticEvaluationSteps,
    } = options;

    if (context !== undefined) {
      validateObject(context, 'context');
      if (!isContext(context)) {
        throw new ERR_INVALID_ARG_TYPE('options.context', 'vm.Context',
                                       context);
      }
    }

    let { identifier } = options;
    if (identifier !== undefined) {
      validateString(identifier, 'options.identifier');
    } else if (context === undefined) {
      identifier = `${defaultModuleName}(${globalModuleId++})`;
    } else if (context[kPerContextModuleId] !== undefined) {
      const curId = context[kPerContextModuleId];
      identifier = `${defaultModuleName}(${curId})`;
      context[kPerContextModuleId] = curId + 1;
    } else {
      identifier = `${defaultModuleName}(0)`;
      ObjectDefineProperty(context, kPerContextModuleId, {
        __proto__: null,
        value: 1,
        writable: true,
        enumerable: false,
        configurable: true,
      });
    }

    if (sourceText !== undefined) {
      this[kWrap] = new ModuleWrap(identifier, context, sourceText,
                                   options.lineOffset ?? 0, options.columnOffset,
                                   options.cachedData);
    } else {
      assert(syntheticEvaluationSteps);
      this[kWrap] = new ModuleWrap(identifier, context,
                                   syntheticExportNames as string[],
                                   syntheticEvaluationSteps);
    }

    this[kContext] = context;
  }

  get identifier(): string {
    validateThisInternalField(this, kWrap, 'Module');
    return this[kWrap].url;
  }

  get context(): VmContext | undefined {
    validateThisInternalField(this, kWrap, 'Module');
    return this[kContext];
  }

  get namespace(): object {
    validateThisInternalField(this, kWrap, 'Module');
    if (this[kWrap].getStatus() < kInstantiated) {
      throw new ERR_VM_MODULE_STATUS('must not be unlinked or linking');
    }
    return this[kWrap].getNamespace();
  }

  get status(): Status {
    validateThisInternalField(this, kWrap, 'Module');
    return STATUS_MAP[this[kWrap].getStatus()];
  }

  get error(): unknown {
    validateThisInternalField(this, kWrap, 'Module');
    if (this[kWrap].getStatus() !== kErrored) {
      throw new ERR_VM_MODULE_STATUS('must be errored');
    }
    return this[kWrap].getError();
  }

  async link(linker: Linker): Promise<void> {
    validateThisInternalField(this, kWrap, 'Module');
    validateFunction(linker, 'linker');
    if (this.status === 'linked') {
      throw new ERR_VM_MODULE_ALREADY_LINKED();
    }
    if (this.status !== 'unlinked') {
      throw new ERR_VM_MODULE_STATUS('must be unlinked');
    }
    await this[kLink](linker);
    this[kWrap].instantiate();
  }

  /** What imports nothing has nothing to link. */
  [kLink](_linker: Linker): Promise<void> {
    return PromiseResolve();
  }

  evaluate(options: { timeout?: number; breakOnSigint?: boolean } = kEmptyObject): Promise<undefined> {
    try {
      validateThisInternalField(this, kWrap, 'Module');
      validateObject(options, 'options');

      let timeout = options.timeout;
      if (timeout === undefined) {
        timeout = -1;
      } else {
        validateUint32(timeout, 'options.timeout', true);
      }
      const { breakOnSigint = false } = options;
      validateBoolean(breakOnSigint, 'options.breakOnSigint');
      const status = this[kWrap].getStatus();
      if (status !== kInstantiated &&
          status !== kEvaluated &&
          status !== kErrored) {
        throw new ERR_VM_MODULE_STATUS(
          'must be one of linked, evaluated, or errored',
        );
      }
      return this[kWrap].evaluate(timeout, breakOnSigint);
    } catch (e) {
      return PromiseReject(e);
    }
  }

  [customInspectSymbol](depth: number, options: InspectOptions): unknown {
    validateThisInternalField(this, kWrap, 'Module');
    if (typeof depth === 'number' && depth < 0)
      return this;

    const constructor = getConstructorOf(this) || Module;
    const o: { __proto__?: object; status?: Status; identifier?: string; context?: object } = { __proto__: { constructor } };
    o.status = this.status;
    o.identifier = this.identifier;
    o.context = this.context;

    ObjectSetPrototypeOf(o, ObjectGetPrototypeOf(this));
    ObjectDefineProperty(o, SymbolToStringTag, {
      __proto__: null,
      value: constructor.name,
      configurable: true,
    });

    return inspect(o, { ...options, customInspect: false });
  }
}

const kNoError: unique symbol = Symbol('kNoError') as typeof kNoError;

class SourceTextModule extends Module {
  #error: unknown = kNoError;
  #statusOverride: Status | undefined;

  #moduleRequests: readonly Request[];
  #dependencySpecifiers: readonly string[] | undefined;

  constructor(sourceText: string, options: SourceTextModuleOptions = kEmptyObject) {
    validateString(sourceText, 'sourceText');
    validateObject(options, 'options');

    const {
      lineOffset = 0,
      columnOffset = 0,
      initializeImportMeta,
      importModuleDynamically,
      context,
      identifier,
      cachedData,
    } = options;

    validateInt32(lineOffset, 'options.lineOffset');
    validateInt32(columnOffset, 'options.columnOffset');

    if (initializeImportMeta !== undefined) {
      validateFunction(initializeImportMeta, 'options.initializeImportMeta');
    }

    if (importModuleDynamically !== undefined) {
      validateFunction(importModuleDynamically, 'options.importModuleDynamically');
    }

    if (cachedData !== undefined) {
      validateBuffer(cachedData, 'options.cachedData');
    }

    super({
      sourceText,
      context,
      identifier,
      lineOffset,
      columnOffset,
      cachedData,
    });

    registerModule(this[kWrap], {
      __proto__: null,
      initializeImportMeta: options.initializeImportMeta,
      importModuleDynamically: options.importModuleDynamically ?
        importModuleDynamicallyWrap(options.importModuleDynamically) :
        undefined,
      // This will take precedence over the referrer as the object being
      // passed into the callbacks.
      callbackReferrer: this,
    });

    this.#moduleRequests = ObjectFreeze(ArrayPrototypeMap(this[kWrap].getModuleRequests(), (request): Request => {
      return ObjectFreeze({
        __proto__: null,
        specifier: request.specifier,
        attributes: request.attributes,
        phase: phaseEnumToPhaseName(request.phase),
      });
    }));
  }

  async [kLink](linker: Linker): Promise<void> {
    this.#statusOverride = 'linking';

    // Iterates the module requests and links with the linker.
    // Modules should be aligned with the moduleRequests array in order.
    const modulePromises: Promise<ModuleWrap>[] = Array(this.#moduleRequests.length);
    // Iterates with index to avoid calling into userspace with `Symbol.iterator`.
    for (let idx = 0; idx < this.#moduleRequests.length; idx++) {
      const { specifier, attributes } = this.#moduleRequests[idx];

      const linkerResult = linker(specifier, this, {
        attributes,
        assert: attributes,
      });
      const modulePromise = PromisePrototypeThen(
        PromiseResolve(linkerResult), async (module: unknown): Promise<ModuleWrap> => {
          if (!isModule(module)) {
            throw new ERR_VM_MODULE_NOT_MODULE();
          }
          if (module.context !== this.context) {
            throw new ERR_VM_MODULE_DIFFERENT_CONTEXT();
          }
          if (module.status === 'errored') {
            throw new ERR_VM_MODULE_LINK_FAILURE(`request for '${specifier}' resolved to an errored module`, module.error);
          }
          if (module.status === 'unlinked') {
            await module[kLink](linker);
          }
          return module[kWrap];
        });
      modulePromises[idx] = modulePromise;
    }

    try {
      const modules = await SafePromiseAllReturnArrayLike(modulePromises);
      this[kWrap].link(modules);
    } catch (e) {
      this.#error = e;
      throw e;
    } finally {
      this.#statusOverride = undefined;
    }
  }

  linkRequests(modules: unknown[]): void {
    validateThisInternalField(this, kWrap, 'SourceTextModule');
    if (this.status !== 'unlinked') {
      throw new ERR_VM_MODULE_STATUS('must be unlinked');
    }
    validateArray(modules, 'modules');
    if (modules.length !== this.#moduleRequests.length) {
      throw new ERR_MODULE_LINK_MISMATCH(
        `Expected ${this.#moduleRequests.length} modules, got ${modules.length}`,
      );
    }
    const moduleWraps = ArrayPrototypeMap(modules, (module) => {
      if (!isModule(module)) {
        throw new ERR_VM_MODULE_NOT_MODULE();
      }
      if (module.context !== this.context) {
        throw new ERR_VM_MODULE_DIFFERENT_CONTEXT();
      }
      return module[kWrap];
    });
    this[kWrap].link(moduleWraps);
  }

  instantiate(): void {
    validateThisInternalField(this, kWrap, 'SourceTextModule');
    if (this.status !== 'unlinked') {
      throw new ERR_VM_MODULE_STATUS('must be unlinked');
    }
    this[kWrap].instantiate();
  }

  get dependencySpecifiers(): readonly string[] {
    this.#dependencySpecifiers ??= ObjectFreeze(
      ArrayPrototypeMap(this.#moduleRequests, (request) => request.specifier));
    return this.#dependencySpecifiers;
  }

  get moduleRequests(): readonly Request[] {
    return this.#moduleRequests;
  }

  get status(): Status {
    if (this.#error !== kNoError) {
      return 'errored';
    }
    if (this.#statusOverride) {
      return this.#statusOverride;
    }
    return super.status;
  }

  get error(): unknown {
    if (this.#error !== kNoError) {
      return this.#error;
    }
    return super.error;
  }

  hasAsyncGraph(): boolean {
    validateThisInternalField(this, kWrap, 'SourceTextModule');
    if (this[kWrap].getStatus() < kInstantiated) {
      throw new ERR_VM_MODULE_STATUS('must be instantiated');
    }
    return this[kWrap].hasAsyncGraph;
  }

  hasTopLevelAwait(): boolean {
    validateThisInternalField(this, kWrap, 'SourceTextModule');
    return this[kWrap].hasTopLevelAwait;
  }

  createCachedData(): Buffer {
    const { status } = this;
    if (status === 'evaluating' ||
        status === 'evaluated' ||
        status === 'errored') {
      throw new ERR_VM_MODULE_CANNOT_CREATE_CACHED_DATA();
    }
    return this[kWrap].createCachedData();
  }
}

class SyntheticModule extends Module {
  constructor(exportNames: string[], evaluateCallback: () => unknown, options: { context?: VmContext; identifier?: string } = kEmptyObject) {
    if (!ArrayIsArray(exportNames) ||
      ArrayPrototypeSome(exportNames, (e) => typeof e !== 'string')) {
      throw new ERR_INVALID_ARG_TYPE('exportNames',
                                     'Array of unique strings',
                                     exportNames);
    } else {
      ArrayPrototypeForEach(exportNames, (name, i) => {
        if (ArrayPrototypeIndexOf(exportNames, name, i + 1) !== -1) {
          throw new ERR_INVALID_ARG_VALUE(`exportNames.${name}`,
                                          name,
                                          'is duplicated');
        }
      });
    }
    validateFunction(evaluateCallback, 'evaluateCallback');

    validateObject(options, 'options');

    const { context, identifier } = options;

    super({
      syntheticExportNames: exportNames,
      syntheticEvaluationSteps: evaluateCallback,
      context,
      identifier,
    });
    // A synthetic module does not have dependencies.
    this[kWrap].instantiate();
  }

  // @ts-expect-error As in Node, it takes nothing and gives nothing.
  link(): void {
    validateThisInternalField(this, kWrap, 'SyntheticModule');
    // No-op for synthetic modules
    // Do not invoke super.link() as it will throw an error.
  }

  setExport(name: string, value: unknown): void {
    validateThisInternalField(this, kWrap, 'SyntheticModule');
    validateString(name, 'name');
    if (this[kWrap].getStatus() < kInstantiated) {
      throw new ERR_VM_MODULE_STATUS('must be linked');
    }
    this[kWrap].setExport(name, value);
  }
}

function importModuleDynamicallyWrap(
  importModuleDynamically: Exclude<ImportModuleDynamically, symbol>,
): ImportModuleDynamicallyCallback {
  const importModuleDynamicallyWrapper: ImportModuleDynamicallyCallback = async (specifier, referrer, attributes, phase) => {
    const phaseName = phaseEnumToPhaseName(phase);
    const m = await ReflectApply(importModuleDynamically, undefined, [specifier, referrer, attributes, phaseName]);
    if (isModuleNamespaceObject(m)) {
      if (phase === kSourcePhase) throw new ERR_VM_MODULE_NOT_MODULE();
      return m;
    }
    if (!isModule(m)) {
      throw new ERR_VM_MODULE_NOT_MODULE();
    }
    if (m.status === 'errored') {
      throw m.error;
    }
    if (phase === kSourcePhase)
      return m[kWrap].getModuleSourceObject();
    return m.namespace;
  };
  return importModuleDynamicallyWrapper;
}

export {
  Module,
  SourceTextModule,
  SyntheticModule,
  importModuleDynamicallyWrap,
};
