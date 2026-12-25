// Ported from Node.js v26.12.1, lib/internal/modules/esm/utils.js (MIT: see crates/vela-node/LICENSE):
// what `import()` in code of `vm` does. Vela's compiler links that of modules.

import type { ImportCallback } from '../../../../typings/internalBinding/contextify';
import { codes } from 'node:internal/errors';
import { emitExperimentalWarning } from 'node:internal/util';
import { getOrInitializeCascadedLoader } from 'node:internal/modules/esm/loader';

const { SafeWeakMap } = primordials;

const {
  ERR_VM_DYNAMIC_IMPORT_CALLBACK_MISSING,
  ERR_VM_DYNAMIC_IMPORT_CALLBACK_MISSING_FLAG,
} = codes;

const {
  vm_dynamic_import_default_internal,
  vm_dynamic_import_main_context_default,
  vm_dynamic_import_missing_flag,
  vm_dynamic_import_no_callback,
} = internalBinding('symbols');
const { setImportModuleDynamicallyCallback } = internalBinding('contextify');
const { host_defined_option_symbol } = internalBinding('util').privateSymbols;

export type ImportModuleDynamicallyCallback = (
  specifier: string, callbackReferrer: object, attributes: Record<string, string>, phase: number,
) => unknown;

export type InitializeImportMetaCallback = (meta: object, callbackReferrer: object) => void;

interface ModuleRegistry {
  __proto__?: null;
  callbackReferrer?: object;
  initializeImportMeta?: InitializeImportMetaCallback;
  importModuleDynamically?: ImportModuleDynamicallyCallback;
}

const moduleRegistries = new SafeWeakMap<symbol, ModuleRegistry>();

/** Says what to do for `import()` in `referrer`, a script, a function or a context. */
export function registerModule(referrer: object, registry: ModuleRegistry): void {
  const { [host_defined_option_symbol]: idSymbol } = referrer as { [key: symbol]: symbol };
  if (idSymbol === vm_dynamic_import_no_callback ||
      idSymbol === vm_dynamic_import_missing_flag ||
      idSymbol === vm_dynamic_import_main_context_default ||
      idSymbol === vm_dynamic_import_default_internal) {
    // The referrer is compiled without custom callbacks, so there is
    // no registry to hold on to. We'll throw
    // ERR_VM_DYNAMIC_IMPORT_CALLBACK_MISSING when a callback is
    // needed.
    return;
  }
  // To prevent it from being GC'ed.
  registry.callbackReferrer ??= referrer;
  moduleRegistries.set(idSymbol, registry);
}

/** Initializes the `import.meta` object of a module of `vm`. */
export function initializeImportMetaObject(symbol: symbol, meta: object): void {
  const data = moduleRegistries.get(symbol);
  if (data?.initializeImportMeta !== undefined) {
    data.initializeImportMeta(meta, data.callbackReferrer as object);
  }
}

/** Proxy the dynamic import to the default loader for classic scripts. */
function defaultImportModuleDynamicallyForScript(
  specifier: string, _phase: number, attributes: Record<string, string>, referrerName: string,
): Promise<unknown> {
  return getOrInitializeCascadedLoader().import(specifier, referrerName, attributes);
}

/** Asynchronously imports a module dynamically using a callback function. The native callback. */
const importModuleDynamicallyCallback: ImportCallback = async function importModuleDynamicallyCallback(
  referrerSymbol, specifier, phase, attributes, referrerName,
) {
  // For user-provided vm.constants.USE_MAIN_CONTEXT_DEFAULT_LOADER, emit the warning
  // and fall back to the default loader.
  if (referrerSymbol === vm_dynamic_import_main_context_default) {
    emitExperimentalWarning('vm.USE_MAIN_CONTEXT_DEFAULT_LOADER');
    return defaultImportModuleDynamicallyForScript(specifier, phase, attributes, referrerName);
  }
  // For script compiled internally that should use the default loader to handle dynamic
  // import, proxy the request to the default loader without the warning.
  if (referrerSymbol === vm_dynamic_import_default_internal) {
    return defaultImportModuleDynamicallyForScript(specifier, phase, attributes, referrerName);
  }

  const registry = moduleRegistries.get(referrerSymbol);
  if (registry !== undefined) {
    const { importModuleDynamically, callbackReferrer } = registry;
    if (importModuleDynamically !== undefined && callbackReferrer !== undefined) {
      return importModuleDynamically(specifier, callbackReferrer, attributes, phase);
    }
  }
  if (referrerSymbol === vm_dynamic_import_missing_flag) {
    throw new ERR_VM_DYNAMIC_IMPORT_CALLBACK_MISSING_FLAG();
  }
  throw new ERR_VM_DYNAMIC_IMPORT_CALLBACK_MISSING();
};

setImportModuleDynamicallyCallback(importModuleDynamicallyCallback);
