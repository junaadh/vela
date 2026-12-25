// Node's `BuiltinModule.getSchemeOnlyModuleNames` (internal/bootstrap/realm), the names
// the REPL completer offers with a `node:` prefix and no bare name.

import { getOptionValue } from 'node:internal/options';

const { ArrayPrototypeIncludes } = primordials;

const schemeOnlyModuleNames: readonly string[] = ['sea', 'test', 'test/reporters'];

// The ones `--experimental-stream-iter` gives.
const streamIterModuleNames: readonly string[] = ['stream/iter', 'zlib/iter'];

export const BuiltinModule = {
  getSchemeOnlyModuleNames(): readonly string[] {
    return schemeOnlyModuleNames;
  },
  // Vela: whether built-in `id` is one only with a flag that was not given.
  isWithheld(id: string): boolean {
    return ArrayPrototypeIncludes(streamIterModuleNames, id) && !getOptionValue('--experimental-stream-iter');
  },
};
