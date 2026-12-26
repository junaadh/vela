// Ported from Node.js v26.12.1, lib/internal/main/embedding.js (MIT: see crates/vela-node/LICENSE).
// The main script of a single executable application that Node's configuration describes and that
// has no file system of its own: the others have a main file, which runs as any does.

import { mainScript, isExperimentalSeaWarningNeeded } from 'vela:node/sea';
import { codes } from 'node:internal/errors';
import { Module, unsetMain } from 'node:internal/modules/cjs/loader';
import { emitWarningSync } from 'node:internal/process/warning';
import { internalCompileFunction } from 'node:internal/vm';
import { pathToFileURL } from 'node:internal/url';

const { ReflectApply, Symbol } = primordials;
const { importFrom } = internalBinding('contextify');
const { ERR_UNKNOWN_BUILTIN_MODULE } = codes;
// As it is before the program can change it.
const { getBuiltinModule } = process;

let warnedAboutBuiltins = false;

/** The `require` of the main script, which has the built-in modules only. */
function embedderRequire(id: string): unknown {
  const found = ReflectApply(getBuiltinModule, process, [id]) as unknown;
  if (found !== undefined) return found;
  if (isExperimentalSeaWarningNeeded() && !warnedAboutBuiltins) {
    emitWarningSync(
      'Currently the require() provided to the main script embedded into ' +
      'single-executable applications only supports loading built-in modules.\n' +
      'To load a module from disk after the single executable application is ' +
      'launched, use require("module").createRequire().\n' +
      'Support for bundled module loading or virtual file systems are under ' +
      'discussions in https://github.com/nodejs/single-executable');
    warnedAboutBuiltins = true;
  }
  throw new ERR_UNKNOWN_BUILTIN_MODULE(id);
}

function embedderRunCjs(content: string, name: string): void {
  // The module is where the executable is when it runs, and its frames have the name the
  // configuration gives the main script.
  const filename = process.execPath;
  const customModule = new Module(filename, undefined);
  const { function: compiledWrapper } = internalCompileFunction(
    content,
    name,
    0,
    0,
    undefined,
    false,
    undefined,
    [],
    ['exports', 'require', 'module', '__filename', '__dirname'],
    Symbol(name),
    (specifier, _, importAttributes) => importFrom(specifier, importAttributes, filename),
  );
  customModule.filename = filename;
  customModule.paths = Module._nodeModulePaths(filename);
  (embedderRequire as typeof embedderRequire & { main?: Module }).main = customModule;
  // Its `this` is not `exports`.
  compiledWrapper(
    customModule.exports,
    embedderRequire,
    customModule,
    filename,
    customModule.path,
  );
}

const { 0: name, 1: content, 2: isModule } = mainScript()!;
// The stub that runs this is no main module.
unsetMain();
if (isModule) {
  const { evaluateMain } = require('node:internal/modules/esm/hooked_loader') as typeof import('node:internal/modules/esm/hooked_loader');
  evaluateMain(pathToFileURL(process.execPath).href, content, false);
} else {
  embedderRunCjs(content, name);
}
