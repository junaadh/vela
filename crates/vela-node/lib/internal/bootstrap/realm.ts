// Node's `BuiltinModule.getSchemeOnlyModuleNames` (internal/bootstrap/realm), the names
// the REPL completer offers with a `node:` prefix and no bare name.

import { getOptionValue } from 'node:internal/options';

const { ArrayPrototypeFilter, SafeMap } = primordials;

const schemeOnly: readonly string[] = ['bench', 'bench/reporters', 'sea', 'sqlite', 'test', 'test/reporters', 'vfs'];

// The built-ins only a flag gives (Node's `builtinModulePolicies`).
const flagOf = new SafeMap<string, string>([
  ['bench', '--experimental-bench'],
  ['bench/reporters', '--experimental-bench'],
  ['sqlite', '--experimental-sqlite'],
  ['stream/iter', '--experimental-stream-iter'],
  ['vfs', '--experimental-vfs'],
  ['zlib/iter', '--experimental-stream-iter'],
]);

// Vela: whether built-in `id` is one only with a flag that was not given.
function isWithheld(id: string): boolean {
  const flag = flagOf.get(id);
  return flag !== undefined && !getOptionValue(flag);
}

export const BuiltinModule = {
  getSchemeOnlyModuleNames(): readonly string[] {
    return ArrayPrototypeFilter(schemeOnly, (id: string) => !isWithheld(id));
  },
  isWithheld,
};
