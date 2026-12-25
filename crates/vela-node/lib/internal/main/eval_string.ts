// Node's `internal/main/eval_string.js` and `eval_stdin.js`: `-e`, `-p` and stdin run as a
// classic script named `[eval]` or `[stdin]`, with the CommonJS bindings Node puts on the
// global object for that script.

import { getOptionValue } from 'node:internal/options';
import { Module, unsetMain } from 'node:internal/modules/cjs/loader';
import { makeRequireFunction } from 'node:internal/modules/helpers';
import { makeContextifyScript, runScriptInThisContext } from 'node:internal/vm';

import { dirname, join } from 'node:path';

const { ObjectDefineProperty, ObjectGetOwnPropertyDescriptor, Symbol } = primordials;

const { importFrom } = internalBinding('contextify');

/** The working directory, else the executable's: the former may be gone. */
function tryGetCwd(): string {
  try {
    return process.cwd();
  } catch {
    return dirname(process.execPath);
  }
}

function defineGlobal(name: string, value: unknown): void {
  ObjectDefineProperty(globalThis, name, {
    __proto__: null,
    value,
    writable: true,
    enumerable: true,
    configurable: true,
  });
}

const source = process._eval;
if (typeof source === 'string') {
  // The CLI still compiles a stub entry so `--require` preloads run first; that stub
  // must not become `require.main`.
  unsetMain();
  const given = getOptionValue('--vela-eval-name');
  const filename = typeof given === 'string' && given.length > 0 ? given : '[eval]';
  const cwd = tryGetCwd();
  // With `-i` the REPL is up already, and keeps its `module`, though not its `require`.
  const own = getOptionValue('--interactive') === true ? ObjectGetOwnPropertyDescriptor(globalThis, 'module') : undefined;
  const module = new Module(filename);
  const path = join(cwd, filename);
  module.filename = path;
  module.paths = Module._nodeModulePaths(cwd);
  const req = makeRequireFunction(module);
  defineGlobal('require', req);
  defineGlobal('module', module);
  defineGlobal('exports', module.exports);
  defineGlobal('__filename', filename);
  defineGlobal('__dirname', '.');
  const script = makeContextifyScript(
    source,                  // code
    filename,                // filename,
    0,                       // lineOffset
    0,                       // columnOffset,
    undefined,               // cachedData
    false,                   // produceCachedData
    undefined,               // parsingContext
    Symbol(filename),        // hostDefinedOptionId
    (specifier, _, importAttributes) => importFrom(specifier, importAttributes, path), // importModuleDynamically
  );
  const result = runScriptInThisContext(script, true, false);
  if (own !== undefined) ObjectDefineProperty(globalThis, 'module', own);
  if (getOptionValue('--print') === true) {
    console.log(result);
  }
}
