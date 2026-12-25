// Ported from Node.js v26.12.1, lib/internal/modules/package_json_reader.js (MIT: see
// crates/vela-node/LICENSE): what `module.findPackageJSON` needs. Vela: the compiler finds the
// package a file is in.

import { codes } from 'node:internal/errors';
import { defaultResolve } from 'node:internal/modules/esm/resolve';
import { fileURLToPath, isURL, pathToFileURL, URL } from 'node:internal/url';
import { validateString } from 'node:internal/validators';
import { readFileSync } from 'node:fs';
import { isAbsolute } from 'node:path';
import { packageScope } from 'vela:eval';
import { internalModuleStat } from 'vela:node/fs';

const {
  JSONParse,
  RegExpPrototypeExec,
  StringPrototypeEndsWith,
  StringPrototypeIndexOf,
  StringPrototypeSlice,
} = primordials;

function parsePackageName(specifier: string, base: string | URL): { packageName: string; isScoped: boolean } {
  let separatorIndex = StringPrototypeIndexOf(specifier, '/');
  let validPackageName = true;
  let isScoped = false;
  if (specifier[0] === '@') {
    isScoped = true;
    if (separatorIndex === -1 || specifier.length === 0) {
      validPackageName = false;
    } else {
      separatorIndex = StringPrototypeIndexOf(specifier, '/', separatorIndex + 1);
    }
  }
  const packageName = separatorIndex === -1 ? specifier : StringPrototypeSlice(specifier, 0, separatorIndex);

  // Package name cannot have leading . and cannot have percent-encoding or \\ separators.
  if (RegExpPrototypeExec(/^\.|%|\\/, packageName) !== null) {
    validPackageName = false;
  }
  if (!validPackageName) {
    throw new codes.ERR_INVALID_MODULE_SPECIFIER(
      `Invalid module "${specifier}" is not a valid package name imported from ${fileURLToPath(base)}`);
  }
  return { packageName, isScoped };
}

/** The `package.json` of the package `specifier` names, seen from `base`. */
function packageJSONPathOf(specifier: string, base: string | URL): string {
  const { packageName, isScoped } = parsePackageName(specifier, base);

  // ResolveSelf
  if (URL.parse(`${base}`)?.protocol !== 'file:') { throw new codes.ERR_INVALID_URL(`${base}`); }
  const own = packageScope(fileURLToPath(base))[0];
  if (own !== undefined) {
    const config = JSONParse(readFileSync(own, 'utf8') as string) as { name?: unknown; exports?: unknown } | null;
    if (config?.exports != null && config.name === packageName) { return own; }
  }

  let packageJSONUrl = new URL(`./node_modules/${packageName}/package.json`, base);
  let packageJSONPath = fileURLToPath(packageJSONUrl);
  let lastPath: string;
  do {
    const stat = internalModuleStat(StringPrototypeSlice(packageJSONPath, 0, packageJSONPath.length - 13));
    // Check for !stat.isDirectory()
    if (stat === 1) { return packageJSONPath; }
    lastPath = packageJSONPath;
    packageJSONUrl = new URL(`${isScoped ? '../' : ''}../../../node_modules/${packageName}/package.json`, packageJSONUrl);
    packageJSONPath = fileURLToPath(packageJSONUrl);
  } while (packageJSONPath.length !== lastPath.length);

  throw new codes.ERR_MODULE_NOT_FOUND(`Cannot find package '${packageName}' imported from ${fileURLToPath(base)}`);
}

const ownConditions: readonly string[] = [];

export function findPackageJSON(specifier: string | URL, base: string | URL = 'data:'): string | undefined {
  if (arguments.length === 0) {
    throw new codes.ERR_MISSING_ARGS('specifier');
  }
  let name: string;
  try {
    name = `${specifier}`;
  } catch (error) {
    validateString(specifier, 'specifier');
    throw error;
  }

  let parentURL = base;
  if (!isURL(base)) {
    validateString(base, 'base');
    parentURL = isAbsolute(base) ? pathToFileURL(base) : new URL(base);
  }

  if (name && name[0] !== '.' && name[0] !== '/' && !URL.canParse(name)) {
    // If `specifier` is a bare specifier.
    return packageJSONPathOf(name, parentURL);
  }

  let resolvedTarget: string;
  try {
    resolvedTarget = defaultResolve(name, { parentURL: `${parentURL}`, conditions: ownConditions, importAttributes: {} }, ownConditions).url;
  } catch (error) {
    const { code, url } = error as { code?: string; url?: string };
    if (code !== 'ERR_UNSUPPORTED_DIR_IMPORT' || url === undefined) { throw error; }
    resolvedTarget = url;
  }

  const target = fileURLToPath(resolvedTarget);
  // The package a directory is in may be its own. Without any it is what was looked at, as in Node.
  return packageScope(StringPrototypeEndsWith(target, '/') ? `${target}package.json` : target)[0] ?? target;
}
