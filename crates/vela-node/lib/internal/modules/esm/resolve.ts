// What Node's lib/internal/modules/esm/resolve.js does for `import()` and
// `import.meta.resolve`: the search itself is the compiler's (vela-front's
// `resolve_import`), which literal imports use too.

import { codes } from 'node:internal/errors';
import { resolveImport } from 'vela:eval';

const { StringPrototypeSlice, StringPrototypeStartsWith } = primordials;

/**
 * The URL `import(specifier)` in the file `parent` loads. `type` is its `type` attribute,
 * `''` without one; `undefined` for `import.meta.resolve`, which does not look at the file.
 */
export function resolve(specifier: string, parent: string, type?: string): string {
  // Code from the command line is in no file: it is in the working directory.
  const from = StringPrototypeStartsWith(parent, '/') ? parent : `${process.cwd()}/${parent}`;
  const found = resolveImport(specifier, from, type);
  if (found.length === 1) {
    return found[0];
  }
  const { 0: code, 1: message } = found;
  if (code === 'ERR_UNKNOWN_BUILTIN_MODULE') {
    throw new codes.ERR_UNKNOWN_BUILTIN_MODULE(specifier);
  }
  throw new codes[code](message);
}
