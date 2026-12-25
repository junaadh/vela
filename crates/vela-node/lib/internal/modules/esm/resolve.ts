// What Node's lib/internal/modules/esm/resolve.js does for `import()` and
// `import.meta.resolve`: the search itself is the compiler's (vela-front's
// `resolve_import`), which literal imports use too.

import { codes } from 'node:internal/errors';
import type { ModuleResolveContext, ModuleResolveResult } from 'node:internal/modules/customization_hooks';
import { defaultGetFormatWithoutErrors } from 'node:internal/modules/esm/get_format';
import { fileURLToPath, isURL, URL } from 'node:internal/url';
import { getOptionValue } from 'node:internal/options';
import { kEmptyObject, setOwnProperty } from 'node:internal/util';
import { resolveImport, takeNotices } from 'vela:eval';

const {
  ArrayIsArray, JSONParse, ObjectKeys, RegExpPrototypeExec, SafeMap, SafeSet, StringPrototypeIncludes, StringPrototypeSplit,
  StringPrototypeStartsWith, decodeURIComponent,
} = primordials;

/**
 * The URL `import(specifier)` in the file or module `parent` loads. `type` is its `type`
 * attribute, `''` without one; `undefined` for `import.meta.resolve`, which does not look at the
 * file. `conditions`: other ones than Node's own and the command line's.
 */
export function resolve(specifier: string, parent: string, type?: string, conditions?: readonly string[]): string {
  // Code from the command line is in no file: it is in the working directory.
  const from = StringPrototypeStartsWith(parent, '/') ? parent :
    StringPrototypeStartsWith(parent, 'file:') ? fileURLToPath(parent) : `${process.cwd()}/${parent}`;
  if (StringPrototypeIncludes(specifier, '%') && (shouldBeTreatedAsRelativeOrAbsolutePath(specifier) || StringPrototypeStartsWith(specifier, 'file:'))) {
    const path = StringPrototypeSplit(StringPrototypeSplit(specifier, '#', 1)[0], '?', 1)[0];
    // What is not well encoded is a `URIError`, unless it has a separator, which the search refuses.
    if (RegExpPrototypeExec(/%2F|%5C/i, path) === null) { decodeURIComponent(path); }
  }
  const found = resolveImport(specifier, from, type, conditions);
  if (hasPackageMap) { emitNotices(takeNotices()); }
  if (found.length === 1) {
    return found[0];
  }
  return refuse(found, specifier);
}

const resolved: Map<string, Map<string, string>> = new SafeMap();
/** The types and URLs of modules that `import()` was let load. */
const loaded: Set<string> = new SafeSet();

/** What `import()` loads: found once, whatever becomes of the file. */
export function resolveImported(specifier: string, parent: string, type: string, attributes: Readonly<Record<string, string>> | undefined): string {
  let known = resolved.get(parent);
  if (known === undefined) {
    known = new SafeMap();
    resolved.set(parent, known);
  }
  const key = `${type}\n${specifier}`;
  const found = known.get(key);
  if (found !== undefined && attributes === undefined) { return found; }
  const keys = attributes === undefined ? [] : ObjectKeys(attributes);
  for (let i = 0; i < keys.length; i++) {
    const name = keys[i];
    if (name === 'type') { continue; }
    // As in Node, they are looked at when the module is loaded, not when it is there.
    const url = found ?? resolve(specifier, parent);
    if (!loaded.has(`${type}\n${url}`)) {
      throw new codes.ERR_IMPORT_ATTRIBUTE_UNSUPPORTED(
        `Import attribute "${name}" with value "${attributes?.[name]}" is not supported in ${url}`);
    }
  }
  const url = found ?? resolve(specifier, parent, type);
  loaded.add(`${type}\n${url}`);
  known.set(key, url);
  return url;
}

/** The search warns of nothing yet but the use of a package map. */
const hasPackageMap = getOptionValue('--experimental-package-map') !== '';

/** Emits the warnings that `takeNotices` of `vela:eval` gave. */
export function emitNotices(notices: readonly string[]): void {
  for (let i = 0; i < notices.length; i += 3) {
    process.emitWarning(notices[i + 2], notices[i], notices[i + 1] === '' ? undefined : notices[i + 1]);
  }
}

/** Why a package map is not one: what fails once more, `read`, `json`, `url` or `path`, and with what. */
function packageMapCause(what: string, given: string, base: string): unknown {
  try {
    if (what === 'url') { return new URL(given, base); }
    if (what === 'path') { return fileURLToPath(given); }
    const { readFileSync } = require('node:fs') as typeof import('node:fs');
    const text = readFileSync(given, 'utf8') as string;
    if (what === 'json') { JSONParse(text); }
  } catch (error) {
    return error;
  }
}

/** Throws what the compiler's search found wrong: the error's code, message and URL, or for
 * `require` of a file a package names that is not there, the package, and of one that may not be
 * read, its path. */
export function refuse(problem: readonly string[], specifier: string): never {
  const { 0: code, 1: message, 2: missing } = problem;
  if (code === 'ERR_UNKNOWN_BUILTIN_MODULE') {
    throw new codes.ERR_UNKNOWN_BUILTIN_MODULE(specifier);
  }
  if (code === 'ERR_INVALID_URL') {
    throw new codes.ERR_INVALID_URL(specifier);
  }
  if (code === 'ERR_UNKNOWN_MODULE_FORMAT') {
    throw new codes.ERR_UNKNOWN_MODULE_FORMAT(message, missing);
  }
  if (code === 'ERR_ACCESS_DENIED') {
    throw new codes.ERR_ACCESS_DENIED(message, 'FileSystemRead', missing);
  }
  if (code === 'MODULE_NOT_FOUND') {
    // Node's `finalizeEsmResolution`.
    const error: Error & { code?: string, path?: string } = new Error(message);
    error.code = code;
    error.path = missing;
    throw error;
  }
  const error: Error & { url?: string } = new codes[code](message);
  if (problem.length > 3) { setOwnProperty(error, 'cause', packageMapCause(problem[3], problem[4], problem[5])); }
  if (missing !== '') { setOwnProperty(error, 'url', missing); }
  throw error;
}

function shouldBeTreatedAsRelativeOrAbsolutePath(specifier: string): boolean {
  if (specifier === '') { return false; }
  if (specifier[0] === '/') { return true; }
  return specifier === '.' || specifier === '..' ||
    StringPrototypeStartsWith(specifier, './') || StringPrototypeStartsWith(specifier, '../');
}

/** Looked for when needed: `node:module` makes its lists when it is loaded, for which the program
 * may have left arrays no iterator. */
function isPublicBuiltin(specifier: string): boolean {
  return (require('node:module') as typeof import('node:module')).isBuiltin(specifier);
}

/** Node's `defaultResolve`: what a specifier is when no hook says otherwise. */
export function defaultResolve(
  given: string | URL, context: Partial<ModuleResolveContext> = kEmptyObject, defaults?: readonly string[],
): ModuleResolveResult {
  const specifier = `${given}`;
  const { parentURL, conditions } = context;
  if (parentURL !== undefined && typeof parentURL !== 'string' && !isURL(parentURL)) {
    throw new codes.ERR_INVALID_ARG_TYPE('parentURL', ['string', 'URL'], parentURL);
  }
  const base = parentURL === undefined ? undefined : `${parentURL}`;
  const relative = shouldBeTreatedAsRelativeOrAbsolutePath(specifier);
  const parsed = relative ? URL.parse(specifier, base) : URL.parse(specifier);
  if (parsed?.protocol === 'data:') {
    return { __proto__: null, url: parsed.href } as ModuleResolveResult;
  }
  if (parsed?.protocol === 'node:') {
    return { __proto__: null, url: specifier } as ModuleResolveResult;
  }
  if (relative ? parsed === null : parsed === null && base !== undefined && StringPrototypeStartsWith(base, 'data:') && !isPublicBuiltin(specifier)) {
    const error: Error & { cause?: unknown } = new codes.ERR_UNSUPPORTED_RESOLVE_REQUEST(specifier, base);
    setOwnProperty(error, 'cause', new codes.ERR_INVALID_URL(specifier));
    throw error;
  }
  if (parsed === null && base !== undefined && !StringPrototypeStartsWith(base, 'file:') && !isPublicBuiltin(specifier)) {
    // A package is looked for in the directories of a file.
    throw new codes.ERR_INVALID_URL(base);
  }
  if (conditions !== undefined && !ArrayIsArray(conditions)) {
    throw new codes.ERR_INVALID_ARG_VALUE('conditions', conditions, 'expected an array');
  }
  // Only the load refuses what is no file.
  if (parsed !== null && parsed.protocol !== 'file:') {
    return { __proto__: null, url: parsed.href, format: defaultGetFormatWithoutErrors(parsed) } as ModuleResolveResult;
  }
  const from = base === undefined || !StringPrototypeStartsWith(base, 'file:') ? `${process.cwd()}/` : base;
  const url = resolve(specifier, from, undefined, conditions === defaults ? undefined : conditions);
  const found = new URL(url);
  return { __proto__: null, url, format: defaultGetFormatWithoutErrors(found) } as ModuleResolveResult;
}

/**
 * `import.meta.resolve` of the module `moduleURL` (Node's initialize_import_meta.js): `find` is the
 * loader's search. A file or directory that is not there has a URL all the same.
 */
export function importMetaResolve(
  specifier: unknown, parentURL: unknown, moduleURL: string, find: (specifier: string, parent: string) => string,
): string {
  // The second argument counts only with the flag.
  const parent = getOptionValue('--experimental-import-meta-resolve') ? parentURL ?? moduleURL : moduleURL;
  try {
    // What is no string or URL is for `defaultResolve` to refuse.
    return find(`${specifier as string}`, parent as string);
  } catch (error) {
    const { code, url } = error as { code?: string; url?: string };
    if (url && (code === 'ERR_UNSUPPORTED_DIR_IMPORT' || code === 'ERR_MODULE_NOT_FOUND')) { return url; }
    throw error;
  }
}

/** Stands for Node's own conditions, which the search has itself. */
const ownConditions: readonly string[] = [];

/** That, when there are no hooks. */
export function resolveFromMeta(specifier: unknown, parentURL: unknown, moduleURL: string): string {
  return importMetaResolve(specifier, parentURL, moduleURL, (name, parent) =>
    defaultResolve(name, { parentURL: parent, conditions: ownConditions, importAttributes: {} }, ownConditions).url);
}
