// Ported from Node.js v26.12.1, lib/internal/modules/helpers.js (MIT: see crates/vela-node/LICENSE).
// The REPL uses `makeRequireFunction` and `addBuiltinLibsToObject`.

import { Module, type Require } from 'node:internal/modules/cjs/loader';
import { builtinModules } from 'node:module';
import { codes } from 'node:internal/errors';
import { validateString } from 'node:internal/validators';

const {
  ArrayPrototypeForEach,
  ObjectDefineProperty,
  ObjectPrototypeHasOwnProperty,
  StringPrototypeIncludes,
} = primordials;

/** Node's `makeRequireFunction`: the `require` a REPL context exposes. */
export function makeRequireFunction(mod: Module): Require {
  if (!(mod instanceof Module)) {
    throw new codes.ERR_INVALID_ARG_TYPE('mod', 'Module', mod);
  }

  function require(id: string): unknown {
    return mod.require(id);
  }

  function resolve(request: string, options?: { paths?: string[] }): string {
    validateString(request, 'request');
    return Module._resolveFilename(request, mod, false, options);
  }

  function paths(request: string): string[] | null {
    validateString(request, 'request');
    return Module._resolveLookupPaths(request, mod);
  }

  resolve.paths = paths;
  require.resolve = resolve;
  require.main = undefined;
  require.extensions = Module._extensions;
  require.cache = Module._cache;
  return require;
}

/** Node's `addBuiltinLibsToObject`: lazy, non-enumerable built-in names on a REPL context. */
export function addBuiltinLibsToObject(object: Record<string, unknown>, dummyModuleName: string): void {
  const dummyModule = new Module(dummyModuleName);

  ArrayPrototypeForEach(builtinModules, (name: string) => {
    if (name[0] === '_' ||
        StringPrototypeIncludes(name, '/') ||
        ObjectPrototypeHasOwnProperty(object, name)) {
      return;
    }

    const setReal = (val: unknown): void => {
      delete object[name];
      object[name] = val;
    };

    ObjectDefineProperty(object, name, {
      __proto__: null,
      get: () => {
        const lib = dummyModule.require(name);
        try {
          ObjectDefineProperty(object, name, {
            __proto__: null,
            get: () => lib,
            set: setReal,
            configurable: true,
            enumerable: false,
          });
        } catch {
          // The property is no longer configurable.
        }
        return lib;
      },
      set: setReal,
      configurable: true,
      enumerable: false,
    });
  });
}
