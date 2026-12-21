// Node's `BuiltinModule.getSchemeOnlyModuleNames` (internal/bootstrap/realm), the names
// the REPL completer offers with a `node:` prefix and no bare name.

const schemeOnlyModuleNames: readonly string[] = ['sea', 'test', 'test/reporters'];

export const BuiltinModule = {
  getSchemeOnlyModuleNames(): readonly string[] {
    return schemeOnlyModuleNames;
  },
};
