// Ported from Node.js v26.12.1, lib/internal/vm.js (MIT: see crates/vela-node/LICENSE).
// `measureMemory` is what Node's contextify binding does.

import { getOptionValue } from 'node:internal/options';
import { validateFunction } from 'node:internal/validators';
import { registerModule } from 'node:internal/modules/esm/utils';
import { importModuleDynamicallyWrap } from 'node:internal/vm/module';
import type { CompiledFunction, ContextifyScript as CompiledScript, MemoryMeasurement } from '../../typings/internalBinding/contextify';

const { FinalizationRegistry, FunctionPrototypeCall, Promise, PromiseResolve, Symbol } = primordials;

const {
  ContextifyScript,
  compileFunction,
  constants: { measureMemory: { execution: kExecution, mode: kMode } },
  isContext,
} = internalBinding('contextify');
const { runInContext } = ContextifyScript.prototype as CompiledScript;
const {
  vm_dynamic_import_default_internal,
  vm_dynamic_import_main_context_default,
  vm_dynamic_import_no_callback,
  vm_dynamic_import_missing_flag,
} = internalBinding('symbols');

/** Node's `VmImportModuleDynamicallyCallback`, or one of the symbols that name a default. */
export type ImportModuleDynamically =
  | ((specifier: string, callbackReferrer: object, attributes: Record<string, string>, phase: string) => unknown)
  | symbol;

/** Retrieves the host-defined option ID based on the provided importModuleDynamically and hint. */
function getHostDefinedOptionId(importModuleDynamically: ImportModuleDynamically | undefined, hint: string): symbol {
  if (importModuleDynamically === vm_dynamic_import_main_context_default ||
      importModuleDynamically === vm_dynamic_import_default_internal) {
    return importModuleDynamically as symbol;
  }

  if (importModuleDynamically !== undefined) {
    // Check that it's either undefined or a function before we pass
    // it into the native constructor.
    validateFunction(importModuleDynamically,
                     'options.importModuleDynamically');
  }
  if (importModuleDynamically === undefined) {
    // We need a default host defined options that are the same for all
    // scripts not needing custom module callbacks so that the isolate
    // compilation cache can be hit.
    return vm_dynamic_import_no_callback;
  }
  // We should've thrown here immediately when we introduced
  // --experimental-vm-modules and importModuleDynamically, but since
  // users are already using this callback to throw a similar error,
  // we also defer the error to the time when an actual import() is called
  // to avoid breaking them. To ensure that the isolate compilation
  // cache can still be hit, use a constant sentinel symbol here.
  if (!getOptionValue('--experimental-vm-modules')) {
    return vm_dynamic_import_missing_flag;
  }

  return Symbol(hint);
}

/** Registers a dynamically imported module for customization. */
function registerImportModuleDynamically(referrer: object, importModuleDynamically: ImportModuleDynamically | undefined): void {
  // If it's undefined or certain known symbol, there's no customization so
  // no need to register anything.
  if (importModuleDynamically === undefined || typeof importModuleDynamically === 'symbol') {
    return;
  }
  registerModule(referrer, {
    __proto__: null,
    importModuleDynamically:
      importModuleDynamicallyWrap(importModuleDynamically),
  });
}

/** Compiles a function from the given code string. */
function internalCompileFunction(
  code: string, filename: string, lineOffset: number, columnOffset: number,
  cachedData: ArrayBufferView | undefined, produceCachedData: boolean, parsingContext: object | undefined,
  contextExtensions: (object | null)[], params: string[] | undefined, hostDefinedOptionId: symbol,
  importModuleDynamically: ImportModuleDynamically | undefined,
): CompiledFunction {
  const result = compileFunction(
    code,
    filename,
    lineOffset,
    columnOffset,
    cachedData,
    produceCachedData,
    parsingContext,
    contextExtensions,
    params,
    hostDefinedOptionId,
  );

  if (produceCachedData) {
    result.function.cachedDataProduced = result.cachedDataProduced;
  }

  if (result.cachedData) {
    result.function.cachedData = result.cachedData;
  }

  if (typeof result.cachedDataRejected === 'boolean') {
    result.function.cachedDataRejected = result.cachedDataRejected;
  }

  registerImportModuleDynamically(result.function, importModuleDynamically);

  return result;
}

/** Creates a contextify script. */
function makeContextifyScript(
  code: string, filename: string, lineOffset: number, columnOffset: number,
  cachedData: ArrayBufferView | undefined, produceCachedData: boolean, parsingContext: object | undefined,
  hostDefinedOptionId: symbol, importModuleDynamically: ImportModuleDynamically | undefined,
): CompiledScript {
  const script = new ContextifyScript(code,
                                      filename,
                                      lineOffset,
                                      columnOffset,
                                      cachedData,
                                      produceCachedData,
                                      parsingContext,
                                      hostDefinedOptionId);

  registerImportModuleDynamically(script, importModuleDynamically);
  return script;
}

/**
 * Runs a script in the current context.
 * Internal version of `vm.Script.prototype.runInThisContext()` which skips argument validation.
 */
function runScriptInThisContext(script: CompiledScript, displayErrors: boolean, breakOnFirstLine: boolean): unknown {
  return FunctionPrototypeCall(
    runInContext,
    script,
    null,                // sandbox - use current context
    -1,                  // timeout
    displayErrors,       // displayErrors
    false,               // breakOnSigint
    breakOnFirstLine,    // breakOnFirstLine
  );
}

const collections = new FinalizationRegistry((then: () => void) => then());

function memoryNow(mode: number): MemoryMeasurement {
  const { heapTotal, heapUsed } = process.memoryUsage();
  const used = (): MemoryMeasurement['total'] => ({ jsMemoryEstimate: heapUsed, jsMemoryRange: [heapUsed, heapTotal] });
  const measured: MemoryMeasurement = { total: used(), WebAssembly: { code: 0, metadata: 0 } };
  if (mode === kMode.DETAILED) {
    // Vela's heap does not say which context a value is of.
    measured.current = used();
    measured.other = [];
  }
  return measured;
}

/** Measured at once when eager, else with the next garbage collection. */
function measureMemory(mode: number, execution: number): Promise<MemoryMeasurement> | undefined {
  if (execution === kExecution.EAGER) return PromiseResolve(memoryNow(mode));
  return new Promise((resolve) => {
    collections.register({}, () => resolve(memoryNow(mode)));
  });
}

export {
  getHostDefinedOptionId,
  internalCompileFunction,
  isContext,
  makeContextifyScript,
  measureMemory,
  registerImportModuleDynamically,
  runScriptInThisContext,
};
