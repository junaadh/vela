// The part of Node.js v26.12.1's lib/internal/modules/esm/loader.js (MIT: see
// crates/vela-node/LICENSE) that the library itself asks for: `import()` of a file or package
// from a given place. Vela's compiler and its runtime loader do what the rest of it does.

import { fileURLToPath } from 'node:internal/url';
import { isAbsolute, join, sep } from 'node:path';

const { StringPrototypeEndsWith, StringPrototypeIncludes, StringPrototypeStartsWith } = primordials;
const { importFrom } = internalBinding('contextify');

/**
 * Node's `normalizeReferrerURL` (internal/modules/helpers), as the path Vela's loader starts
 * from: one in the working directory for a name that is neither a path nor a URL, and one in
 * a directory for that directory. One with a query stays a URL.
 */
export function referrerPath(referrerName: string | undefined): string {
  if (referrerName === undefined) return join(process.cwd(), 'script');
  const path = StringPrototypeStartsWith(referrerName, 'file://') ? fileURLToPath(referrerName) : referrerName;
  if (!isAbsolute(path)) return join(process.cwd(), 'script');
  // Its query makes it another module, which finds its own imports.
  if (path !== referrerName && StringPrototypeIncludes(referrerName, '?')) return referrerName;
  return StringPrototypeEndsWith(path, sep) ? join(path, 'script') : path;
}

class ModuleLoader {
  import(specifier: string | URL, parentURL: string | undefined, importAttributes: Record<string, string>): Promise<Record<string, unknown>> {
    return importFrom(`${specifier}`, importAttributes, referrerPath(parentURL)) as Promise<Record<string, unknown>>;
  }
}

let cascadedLoader: ModuleLoader | undefined;

export function getOrInitializeCascadedLoader(): ModuleLoader {
  return cascadedLoader ??= new ModuleLoader();
}