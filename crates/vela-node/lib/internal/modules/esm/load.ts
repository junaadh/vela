// Ported from Node.js v26.12.1, lib/internal/modules/esm/load.js (MIT: see
// crates/vela-node/LICENSE): the last step of the `load` hooks. Without hooks the compiler reads
// the modules itself.

import { Buffer } from 'node:buffer';
import { codes } from 'node:internal/errors';
import type { ImportAttributes, ModuleLoadContext, ModuleLoadResult, ModuleSource } from 'node:internal/modules/customization_hooks';
import { defaultGetFormat } from 'node:internal/modules/esm/get_format';
import { URL } from 'node:internal/url';
import { validateString } from 'node:internal/validators';
import { readFileSync } from 'node:fs';

const {
  ObjectCreate,
  ObjectKeys,
  ObjectPrototypeHasOwnProperty,
  RegExpPrototypeExec,
  StringPrototypeIndexOf,
  StringPrototypeSlice,
  decodeURIComponent,
} = primordials;

function getSourceSync(url: URL): Buffer {
  if (url.protocol === 'file:') {
    return readFileSync(url) as Buffer;
  }
  // `data:`, the one other protocol that comes here.
  const { pathname } = url;
  const comma = StringPrototypeIndexOf(pathname, ',');
  if (comma === -1) {
    throw new codes.ERR_INVALID_URL(url.href);
  }
  const body = decodeURIComponent(StringPrototypeSlice(pathname, comma + 1) + url.search);
  const base64 = RegExpPrototypeExec(/;\s*base64\s*$/i, StringPrototypeSlice(pathname, 0, comma)) !== null;
  return Buffer.from(body, base64 ? 'base64' : 'utf8');
}

/** Node's `validateAttributes` (internal/modules/esm/assert). */
function validateAttributes(url: string, format: string | null | undefined, attributes: ImportAttributes | undefined): void {
  const unsupported = (key: string, value: unknown) =>
    new codes.ERR_IMPORT_ATTRIBUTE_UNSUPPORTED(`Import attribute "${key}" with value "${value}" is not supported in ${url}`);
  const given = attributes ?? ObjectCreate(null) as ImportAttributes;
  const keys = ObjectKeys(given);
  for (let i = 0; i < keys.length; i++) {
    if (keys[i] !== 'type') { throw unsupported(keys[i], given[keys[i]]); }
  }
  // Other formats take any, to allow new ones in the future.
  const json = format === 'json';
  if (!json && format !== 'builtin' && format !== 'commonjs' && format !== 'module' && format !== 'wasm') { return; }
  if (!ObjectPrototypeHasOwnProperty(given, 'type')) {
    if (json) {
      throw new codes.ERR_IMPORT_ATTRIBUTE_MISSING(`Module "${url}" needs an import attribute of "type: json"`);
    }
    return;
  }
  const { type } = given;
  if (json && type === 'json') { return; }
  validateString(type, 'type');
  if (type !== 'json') { throw unsupported('type', type); }
  throw new codes.ERR_IMPORT_ATTRIBUTE_TYPE_INCOMPATIBLE(`Module "${url}" is not of type "json"`);
}

/** `forHooks`: as the last step of the hooks of `module.register`, which leave the source of a
 * CommonJS module to `require`'s loader. */
function loadSource(url: string, context: ModuleLoadContext, forHooks: boolean): ModuleLoadResult {
  const { importAttributes } = context;
  let { format } = context;
  let source: ModuleSource | null | undefined = context.source;
  const parsed = new URL(url);
  const { protocol } = parsed;
  if (protocol !== 'file:' && protocol !== 'data:' && protocol !== 'node:') {
    throw new codes.ERR_UNSUPPORTED_ESM_URL_SCHEME(protocol === 'http:' || protocol === 'https:' ?
      `Only URLs with a scheme in: file and data are supported by the default ESM loader. Received protocol '${protocol}'` :
      `Only URLs with a scheme in: file, data, and node are supported by the default ESM loader. Received protocol '${protocol}'`);
  }

  if (protocol === 'node:') {
    source = null;
    format ??= 'builtin';
  } else if (format === 'addon') {
    // Skip loading addon file content. It must be loaded with dlopen from file system.
    source = null;
  } else if (!forHooks || format !== 'commonjs') {
    source ??= getSourceSync(parsed);
    // Now that we have the source for the module, run `defaultGetFormat` to detect its format.
    if (format == null) {
      format = defaultGetFormat(parsed, `${source}`);
      if (forHooks && format === 'commonjs') { source = null; }
    }
  }
  validateAttributes(url, format, importAttributes);
  return { __proto__: null, format, responseURL: url, source } as ModuleLoadResult;
}

/** The source and format of `url`, for what `import` asks. */
export function defaultLoadSync(url: string, context: ModuleLoadContext): ModuleLoadResult {
  return loadSource(url, context, false);
}

/** Node's `defaultLoad`, for the hooks of `module.register`. */
export function defaultLoad(url: string, context: ModuleLoadContext): ModuleLoadResult {
  return loadSource(url, context, true);
}

export function throwUnknownModuleFormat(url: string, format: string | null | undefined): never {
  const dataUrl = RegExpPrototypeExec(
    /^data:([^/]+\/[^;,]+)(?:;[^,]*)?,/,
    url,
  );
  throw new codes.ERR_UNKNOWN_MODULE_FORMAT(dataUrl ? dataUrl[1] : format, url);
}
