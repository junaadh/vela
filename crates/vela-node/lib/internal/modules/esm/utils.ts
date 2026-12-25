// Ported from Node.js v26.12.1, lib/internal/modules/esm/utils.js (MIT: see crates/vela-node/LICENSE):
// what `import()` in code of `vm` does. Vela's compiler links that of modules.

import type { ImportCallback } from '../../../../typings/internalBinding/contextify';
import { codes } from 'node:internal/errors';
import { emitExperimentalWarning } from 'node:internal/util';
import { fileURLToPath } from 'node:internal/url';
import { isAbsolute, join } from 'node:path';

const { SafeWeakMap, StringPrototypeStartsWith } = primordials;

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
const { importFrom, setImportModuleDynamicallyCallback } = internalBinding('contextify');
const { host_defined_option_symbol } = internalBinding('util').privateSymbols;

export type ImportModuleDynamicallyCallback = (
  specifier: string, callbackReferrer: object, attributes: Record<string, string>, phase: number,
) => unknown;

interface ModuleRegistry {
  callbackReferrer?: object;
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

/**
 * Node's `normalizeReferrerURL` (internal/modules/helpers), as the path Vela's loader starts
 * from: one in the working directory for a name that is neither a path nor a URL.
 */
function referrerPath(referrerName: string): string {
  if (StringPrototypeStartsWith(referrerName, 'file://')) {
    return fileURLToPath(referrerName);
  }
  return isAbsolute(referrerName) ? referrerName : join(process.cwd(), 'script');
}

/** Proxy the dynamic import to the default loader for classic scripts. */
function defaultImportModuleDynamicallyForScript(
  specifier: string, _phase: number, attributes: Record<string, string>, referrerName: string,
): Promise<unknown> {
  return importFrom(specifier, attributes, referrerPath(referrerName));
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
  if (registry?.importModuleDynamically !== undefined && registry.callbackReferrer !== undefined) {
    return registry.importModuleDynamically(specifier, registry.callbackReferrer, attributes, phase);
  }
  if (referrerSymbol === vm_dynamic_import_missing_flag) {
    throw new ERR_VM_DYNAMIC_IMPORT_CALLBACK_MISSING_FLAG();
  }
  throw new ERR_VM_DYNAMIC_IMPORT_CALLBACK_MISSING();
};

setImportModuleDynamicallyCallback(importModuleDynamicallyCallback);
