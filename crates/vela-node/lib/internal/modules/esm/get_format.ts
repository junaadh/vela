// Ported from Node.js v26.12.1, lib/internal/modules/esm/get_format.js (MIT: see crates/vela-node/LICENSE).
// The REPL completer reads the extension map. Type stripping is on by default, as in Node 26.
// Vela: the compiler finds a file's package and whether its source has module syntax.

import { codes } from 'node:internal/errors';
import type { ImportAttributes } from 'node:internal/modules/customization_hooks';
import { getOptionValue } from 'node:internal/options';
import { fileURLToPath, pathToFileURL, type URL } from 'node:internal/url';
import { isAbsolute } from 'node:path';
import { moduleRequests, packageScope } from 'vela:eval';

const {
  RegExpPrototypeExec,
  StringPrototypeCharCodeAt,
  StringPrototypeSlice,
} = primordials;

export const extensionFormatMap: { [extension: string]: string } = {
  __proto__: null,
  '.cjs': 'commonjs',
  '.js': 'module',
  '.json': 'json',
  '.mjs': 'module',
  '.wasm': 'wasm',
  '.ts': 'module-typescript',
  '.mts': 'module-typescript',
  '.cts': 'commonjs-typescript',
};

function mimeToFormat(mime: string | null): string | null {
  if (mime === null) { return null; }
  if (
    RegExpPrototypeExec(
      /^\s*(text|application)\/javascript\s*(;\s*charset=utf-?8\s*)?$/i,
      mime,
    ) !== null
  ) { return 'module'; }
  if (mime === 'application/json') { return 'json'; }
  if (mime === 'application/wasm') { return 'wasm'; }
  if (
    getOptionValue('--experimental-import-text') &&
    RegExpPrototypeExec(
      /^\s*text\/plain\s*(;\s*charset=utf-?8\s*)?$/i,
      mime,
    ) !== null
  ) { return 'text'; }
  return null;
}

/** `source` undefined: not read yet; an empty file's is `''`, a CommonJS module. `suffix`: `-typescript` for TypeScript. */
function detectModuleFormat(source: string | undefined, url: URL, suffix: string): string | null {
  if (source === undefined) { return null; }
  const detected = moduleRequests(url.href, suffix === '' ? '' : 'typescript', source);
  return (detected === undefined ? 'commonjs' : 'module') + suffix;
}

function getDataProtocolModuleFormat(parsed: URL): string | null {
  const match = RegExpPrototypeExec(
    /^([^/]+\/[^;,]+)(?:;[^,]*)?,/,
    parsed.pathname,
  );
  return mimeToFormat(match === null ? null : match[1]);
}

const DOT_CODE = 46;
const SLASH_CODE = 47;

/** Node's `path.extname` of a URL's path. */
export function extname(url: URL): string {
  const { pathname } = url;
  for (let i = pathname.length - 1; i > 0; i--) {
    switch (StringPrototypeCharCodeAt(pathname, i)) {
      case SLASH_CODE:
        return '';

      case DOT_CODE:
        return StringPrototypeCharCodeAt(pathname, i - 1) === SLASH_CODE ? '' : StringPrototypeSlice(pathname, i);
    }
  }
  return '';
}

function getFileProtocolModuleFormat(url: URL, source: string | undefined, ignoreErrors: boolean): string | null | undefined {
  const ext = extname(url);

  if (ext === '.js' || ext === '.ts' || ext === '') {
    const suffix = ext === '.ts' ? '-typescript' : '';
    const type = packageScope(fileURLToPath(url))[1];
    if (type === 'module' || type === 'commonjs') {
      return type + suffix;
    }
    // The controlling `package.json` file has no `type` field.
    // `source` is undefined when this is called from `defaultResolve`;
    // but this gets called again from `defaultLoadSync`.
    return detectModuleFormat(source, url, suffix);
  }

  const format = extensionFormatMap[ext];
  if (format) { return format; }

  // Explicit undefined return indicates load hook should rerun format check
  if (ignoreErrors) { return undefined; }
  throw new codes.ERR_UNKNOWN_FILE_EXTENSION(`Unknown file extension "${ext}" for ${fileURLToPath(url)}`);
}

function getFormat(url: URL, source: string | undefined, ignoreErrors: boolean): string | null | undefined {
  switch (url.protocol) {
    case 'data:': return getDataProtocolModuleFormat(url);
    case 'file:': return getFileProtocolModuleFormat(url, source, ignoreErrors);
    case 'node:': return 'builtin';
    default: return null;
  }
}

/** If the caller explicitly requests text format via import attributes, honor it regardless of file extension. */
function isExperimentalTextImport(importAttributes: ImportAttributes | undefined): boolean {
  return importAttributes?.type === 'text' && getOptionValue('--experimental-import-text') === true;
}

export function defaultGetFormatWithoutErrors(url: URL, importAttributes?: ImportAttributes): string | null | undefined {
  return isExperimentalTextImport(importAttributes) ? 'text' : getFormat(url, undefined, true);
}

/** The format of a file from its name and package, for `require`. */
export function formatOfFile(filename: string): string | undefined {
  return isAbsolute(filename) ? defaultGetFormatWithoutErrors(pathToFileURL(filename)) ?? undefined : undefined;
}

export function defaultGetFormat(url: URL, source: string, importAttributes?: ImportAttributes): string | null | undefined {
  return isExperimentalTextImport(importAttributes) ? 'text' : getFormat(url, source, false);
}
