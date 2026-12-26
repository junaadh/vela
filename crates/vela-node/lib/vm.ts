// Ported from Node.js v26.12.1, lib/vm.js (MIT: see crates/vela-node/LICENSE).

import { codes } from 'node:internal/errors';
import {
  kValidateObjectAllowArray,
  kValidateObjectAllowNullable,
  validateArray,
  validateBoolean,
  validateBuffer,
  validateInt32,
  validateObject,
  validateOneOf,
  validateString,
  validateStringArray,
  validateUint32,
} from 'node:internal/validators';
import { emitExperimentalWarning, kEmptyObject } from 'node:internal/util';
import {
  getHostDefinedOptionId,
  internalCompileFunction,
  isContext as _isContext,
  measureMemory as _measureMemory,
  registerImportModuleDynamically,
  type ImportModuleDynamically,
} from 'node:internal/vm';
import { getOptionValue } from 'node:internal/options';
import { contextGC } from 'node:internal/gc';
import { Module, SourceTextModule, SyntheticModule } from 'node:internal/vm/module';
import type { ContextifyScript as CompiledScript, MemoryMeasurement } from '../typings/internalBinding/contextify';

const {
  ArrayPrototypeForEach,
  ObjectAssign,
  ObjectFreeze,
  ObjectPrototype,
  PromiseReject,
  ReflectApply,
  Symbol,
} = primordials;

const { ContextifyScript, constants: bindingConstants, makeContext, setContextGC } = internalBinding('contextify');
const { ERR_CONTEXT_NOT_INITIALIZED, ERR_INVALID_ARG_TYPE } = codes;
const { vm_context_no_contextify, vm_dynamic_import_main_context_default } = internalBinding('symbols');
const kParsingContext = Symbol('script parsing context');

type Context = Record<string, unknown>;

interface CodeGeneration {
  strings?: boolean;
  wasm?: boolean;
}

export interface ContextOptions {
  name?: string;
  origin?: string;
  codeGeneration?: CodeGeneration;
  microtaskMode?: string;
  importModuleDynamically?: ImportModuleDynamically;
}

export interface ScriptOptions {
  filename?: string;
  lineOffset?: number;
  columnOffset?: number;
  cachedData?: ArrayBufferView;
  produceCachedData?: boolean;
  importModuleDynamically?: ImportModuleDynamically;
  [kParsingContext]?: object;
}

export interface RunningScriptOptions {
  displayErrors?: boolean;
  timeout?: number;
  breakOnSigint?: boolean;
}

export interface RunningScriptInNewContextOptions extends RunningScriptOptions {
  contextName?: string;
  contextOrigin?: string;
  contextCodeGeneration?: CodeGeneration;
  microtaskMode?: string;
}

type RunArguments = Parameters<CompiledScript['runInContext']>;

/**
 * Check if object is a context object created by vm.createContext().
 * @throws {TypeError} If object is not an object in the first place, throws TypeError.
 */
function isContext(object: unknown): boolean {
  validateObject(object, 'object', kValidateObjectAllowArray);

  return _isContext(object as object);
}

class Script extends ContextifyScript {
  constructor(code: unknown, options: ScriptOptions | string = kEmptyObject as ScriptOptions) {
    code = `${code}`;
    if (typeof options === 'string') {
      options = { filename: options };
    } else {
      validateObject(options, 'options');
    }

    const {
      filename = 'evalmachine.<anonymous>',
      lineOffset = 0,
      columnOffset = 0,
      cachedData,
      produceCachedData = false,
      importModuleDynamically,
      [kParsingContext]: parsingContext,
    } = options;

    validateString(filename, 'options.filename');
    validateInt32(lineOffset, 'options.lineOffset');
    validateInt32(columnOffset, 'options.columnOffset');
    if (cachedData !== undefined) {
      validateBuffer(cachedData, 'options.cachedData');
    }
    validateBoolean(produceCachedData, 'options.produceCachedData');

    const hostDefinedOptionId =
        getHostDefinedOptionId(importModuleDynamically, filename);
    super(code as string,
          filename,
          lineOffset,
          columnOffset,
          cachedData,
          produceCachedData,
          parsingContext,
          hostDefinedOptionId);

    registerImportModuleDynamically(this, importModuleDynamically);
  }

  runInThisContext(options?: RunningScriptOptions): unknown {
    const { breakOnSigint, args } = getRunInContextArgs(null, options);
    if (breakOnSigint && process.listenerCount('SIGINT') > 0) {
      return sigintHandlersWrap(super.runInContext, this, args);
    }
    return ReflectApply(super.runInContext, this, args);
  }

  // @ts-expect-error Node overrides the binding's method with another signature.
  runInContext(contextifiedObject: object, options?: RunningScriptOptions): unknown {
    validateContext(contextifiedObject);
    const { breakOnSigint, args } = getRunInContextArgs(
      contextifiedObject,
      options,
    );
    if (breakOnSigint && process.listenerCount('SIGINT') > 0) {
      return sigintHandlersWrap(super.runInContext, this, args);
    }
    return ReflectApply(super.runInContext, this, args);
  }

  runInNewContext(contextObject?: object | symbol, options?: RunningScriptInNewContextOptions): unknown {
    const context = createContext(contextObject, getContextOptions(options));
    return this.runInContext(context, options);
  }
}

function validateContext(contextifiedObject: unknown): void {
  if (!isContext(contextifiedObject)) {
    throw new ERR_INVALID_ARG_TYPE('contextifiedObject', 'vm.Context',
                                   contextifiedObject);
  }
}

function getRunInContextArgs(
  contextifiedObject: object | null, options: RunningScriptOptions = kEmptyObject,
): { breakOnSigint: boolean; args: RunArguments } {
  validateObject(options, 'options');

  let timeout = options.timeout;
  if (timeout === undefined) {
    timeout = -1;
  } else {
    validateUint32(timeout, 'options.timeout', true);
  }

  const {
    displayErrors = true,
    breakOnSigint = false,
  } = options;

  validateBoolean(displayErrors, 'options.displayErrors');
  validateBoolean(breakOnSigint, 'options.breakOnSigint');

  return {
    breakOnSigint,
    args: [
      contextifiedObject,
      timeout,
      displayErrors,
      breakOnSigint,
      false,
    ],
  };
}

function getContextOptions(options?: RunningScriptInNewContextOptions): ContextOptions {
  if (!options)
    return {};
  const contextOptions: ContextOptions = {
    name: options.contextName,
    origin: options.contextOrigin,
    codeGeneration: undefined,
    microtaskMode: options.microtaskMode,
  };
  if (contextOptions.name !== undefined)
    validateString(contextOptions.name, 'options.contextName');
  if (contextOptions.origin !== undefined)
    validateString(contextOptions.origin, 'options.contextOrigin');
  if (options.contextCodeGeneration !== undefined) {
    validateObject(options.contextCodeGeneration,
                   'options.contextCodeGeneration');
    const { strings, wasm } = options.contextCodeGeneration;
    if (strings !== undefined)
      validateBoolean(strings, 'options.contextCodeGeneration.strings');
    if (wasm !== undefined)
      validateBoolean(wasm, 'options.contextCodeGeneration.wasm');
    contextOptions.codeGeneration = { strings, wasm };
  }
  if (options.microtaskMode !== undefined)
    validateString(options.microtaskMode, 'options.microtaskMode');
  return contextOptions;
}

let defaultContextNameIndex = 1;
function createContext(
  contextObject: object | symbol = { __proto__: ObjectPrototype }, options: ContextOptions = kEmptyObject,
): Context {
  if (contextObject !== vm_context_no_contextify && isContext(contextObject)) {
    return contextObject as Context;
  }

  validateObject(options, 'options');

  const {
    name = `VM Context ${defaultContextNameIndex++}`,
    origin,
    codeGeneration,
    microtaskMode,
    importModuleDynamically,
  } = options;

  validateString(name, 'options.name');
  if (origin !== undefined)
    validateString(origin, 'options.origin');
  if (codeGeneration !== undefined)
    validateObject(codeGeneration, 'options.codeGeneration');

  let strings = true;
  let wasm = true;
  if (codeGeneration !== undefined) {
    ({ strings = true, wasm = true } = codeGeneration);
    validateBoolean(strings, 'options.codeGeneration.strings');
    validateBoolean(wasm, 'options.codeGeneration.wasm');
  }

  validateOneOf(microtaskMode,
                'options.microtaskMode',
                ['afterEvaluate', undefined]);
  const microtaskQueue = (microtaskMode === 'afterEvaluate');

  const hostDefinedOptionId =
    getHostDefinedOptionId(importModuleDynamically, name);

  const result = makeContext(contextObject, name, origin, strings, wasm, microtaskQueue, hostDefinedOptionId);
  const gc = contextGC();
  if (gc !== undefined) setContextGC(result, gc);
  // Register the context scope callback after the context was initialized.
  registerImportModuleDynamically(result, importModuleDynamically);
  return result;
}

function createScript(code: unknown, options?: ScriptOptions | string): Script {
  return new Script(code, options);
}

function sigintHandlersWrap(fn: CompiledScript['runInContext'], thisArg: Script, argsArray: RunArguments): unknown {
  const sigintListeners = process.rawListeners('SIGINT');

  process.removeAllListeners('SIGINT');

  try {
    return ReflectApply(fn, thisArg, argsArray);
  } finally {
    // Add using the public methods so that the `newListener` handler of
    // process can re-attach the listeners.
    ArrayPrototypeForEach(sigintListeners, (listener) => {
      process.addListener('SIGINT', listener);
    });
  }
}

function runInContext(
  code: unknown, contextifiedObject: object, options?: (ScriptOptions & RunningScriptOptions) | string,
): unknown {
  validateContext(contextifiedObject);
  if (typeof options === 'string') {
    options = {
      filename: options,
      [kParsingContext]: contextifiedObject,
    };
  } else {
    options = { ...options, [kParsingContext]: contextifiedObject };
  }
  return createScript(code, options)
    .runInContext(contextifiedObject, options);
}

function runInNewContext(
  code: unknown, contextObject?: object | symbol, options?: (ScriptOptions & RunningScriptInNewContextOptions) | string,
): unknown {
  if (typeof options === 'string') {
    options = { filename: options };
  }
  contextObject = createContext(contextObject, getContextOptions(options));
  options = { ...options, [kParsingContext]: contextObject };
  return createScript(code, options).runInNewContext(contextObject, options);
}

function runInThisContext(code: unknown, options?: (ScriptOptions & RunningScriptOptions) | string): unknown {
  if (typeof options === 'string') {
    options = { filename: options };
  }
  return createScript(code, options).runInThisContext(options);
}

export interface CompileFunctionOptions extends ScriptOptions {
  parsingContext?: object;
  contextExtensions?: (object | null)[];
}

function compileFunction(
  code: string, params?: string[], options: CompileFunctionOptions = kEmptyObject as CompileFunctionOptions,
): (...args: unknown[]) => unknown {
  validateString(code, 'code');
  validateObject(options, 'options');
  if (params !== undefined) {
    validateStringArray(params, 'params');
  }
  const {
    filename = '',
    columnOffset = 0,
    lineOffset = 0,
    cachedData = undefined,
    produceCachedData = false,
    parsingContext = undefined,
    contextExtensions = [],
    importModuleDynamically,
  } = options;

  validateString(filename, 'options.filename');
  validateInt32(columnOffset, 'options.columnOffset');
  validateInt32(lineOffset, 'options.lineOffset');
  if (cachedData !== undefined)
    validateBuffer(cachedData, 'options.cachedData');
  validateBoolean(produceCachedData, 'options.produceCachedData');
  if (parsingContext !== undefined) {
    if (
      typeof parsingContext !== 'object' ||
      parsingContext === null ||
      !isContext(parsingContext)
    ) {
      throw new ERR_INVALID_ARG_TYPE(
        'options.parsingContext',
        'Context',
        parsingContext,
      );
    }
  }
  validateArray(contextExtensions, 'options.contextExtensions');
  ArrayPrototypeForEach(contextExtensions, (extension, i) => {
    const name = `options.contextExtensions[${i}]`;
    validateObject(extension, name, kValidateObjectAllowNullable);
  });

  const hostDefinedOptionId =
      getHostDefinedOptionId(importModuleDynamically, filename);

  return internalCompileFunction(
    code, filename, lineOffset, columnOffset,
    cachedData, produceCachedData, parsingContext, contextExtensions,
    params, hostDefinedOptionId, importModuleDynamically,
  ).function;
}

const measureMemoryModes = {
  summary: bindingConstants.measureMemory.mode.SUMMARY,
  detailed: bindingConstants.measureMemory.mode.DETAILED,
};

const measureMemoryExecutions = {
  default: bindingConstants.measureMemory.execution.DEFAULT,
  eager: bindingConstants.measureMemory.execution.EAGER,
};

function measureMemory(
  options: { mode?: 'summary' | 'detailed'; execution?: 'default' | 'eager' } = kEmptyObject,
): Promise<MemoryMeasurement> {
  emitExperimentalWarning('vm.measureMemory');
  validateObject(options, 'options');
  const { mode = 'summary', execution = 'default' } = options;
  validateOneOf(mode, 'options.mode', ['summary', 'detailed']);
  validateOneOf(execution, 'options.execution', ['default', 'eager']);
  const result = _measureMemory(measureMemoryModes[mode],
                                measureMemoryExecutions[execution]);
  if (result === undefined) {
    return PromiseReject(new ERR_CONTEXT_NOT_INITIALIZED());
  }
  return result;
}

const constants = {
  __proto__: null,
  USE_MAIN_CONTEXT_DEFAULT_LOADER: vm_dynamic_import_main_context_default,
  DONT_CONTEXTIFY: vm_context_no_contextify,
};

ObjectFreeze(constants);

export {
  Script,
  createContext,
  createScript,
  runInContext,
  runInNewContext,
  runInThisContext,
  isContext,
  compileFunction,
  measureMemory,
  constants,
};

const vmExports = {
  Script,
  createContext,
  createScript,
  runInContext,
  runInNewContext,
  runInThisContext,
  isContext,
  compileFunction,
  measureMemory,
  constants,
};

// Node adds these before the program runs.
if (getOptionValue('--experimental-vm-modules')) {
  ObjectAssign(vmExports, { Module, SourceTextModule, SyntheticModule });
}

export { vmExports as 'module.exports' };
export default vmExports;
