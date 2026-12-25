// Ported from Node.js v26.12.1, lib/internal/modules/esm/assert.js (MIT: see crates/vela-node/LICENSE).

import { codes } from 'node:internal/errors';
import type { ImportAttributes } from 'node:internal/modules/customization_hooks';
import { getOptionValue } from 'node:internal/options';
import { validateString } from 'node:internal/validators';

const {
  ArrayPrototypeFilter,
  ArrayPrototypeIncludes,
  ArrayPrototypePush,
  ObjectCreate,
  ObjectKeys,
  ObjectPrototypeHasOwnProperty,
  ObjectValues,
} = primordials;

// The HTML spec has an implied default type of `'javascript'`.
export const kImplicitTypeAttribute = 'javascript';

/** The import attributes type (the value of `type` in `with { type: 'json' }`) of each module format. */
const formatTypeMap: { __proto__: null, [format: string]: string | null | undefined } = {
  __proto__: null,
  'builtin': kImplicitTypeAttribute,
  'commonjs': kImplicitTypeAttribute,
  'json': 'json',
  'module': kImplicitTypeAttribute,
  'wasm': kImplicitTypeAttribute,
};

/**
 * The HTML spec disallows the default type to be explicitly specified
 * (for now); so `import './file.js'` is okay but
 * `import './file.js' with { type: 'javascript' }` throws.
 */
const supportedTypeAttributes = ArrayPrototypeFilter(
  ObjectValues(formatTypeMap),
  (type) => type !== kImplicitTypeAttribute);

let importAttributesInitialized = false;

function initializeImportAttributes(): void {
  if (importAttributesInitialized) {
    return;
  }

  importAttributesInitialized = true;

  if (getOptionValue('--experimental-import-text')) {
    formatTypeMap.text = 'text';
    ArrayPrototypePush(supportedTypeAttributes, 'text');
  }
}

function unsupported(key: string, value: unknown, url: string): Error {
  return new codes.ERR_IMPORT_ATTRIBUTE_UNSUPPORTED(`Import attribute "${key}" with value "${value}" is not supported in ${url}`);
}

/** Tests a module's import attributes: throws if the format and type attribute are incompatible. */
export function validateAttributes(
  url: string, format: string | null | undefined, importAttributes: ImportAttributes = ObjectCreate(null) as ImportAttributes,
): true {
  initializeImportAttributes();

  const keys = ObjectKeys(importAttributes);
  for (let i = 0; i < keys.length; i++) {
    if (keys[i] !== 'type') {
      throw unsupported(keys[i], importAttributes[keys[i]], url);
    }
  }
  const validType = formatTypeMap[`${format}`];

  switch (validType) {
    case undefined:
      // Ignore attributes for module formats we don't recognize, to allow new
      // formats in the future.
      return true;

    case kImplicitTypeAttribute:
      // This format doesn't allow an import type attribute, so the property
      // must not be set on the import attributes object.
      if (!ObjectPrototypeHasOwnProperty(importAttributes, 'type')) {
        return true;
      }
      return handleInvalidType(url, importAttributes.type);

    case importAttributes.type:
      // The type attribute is the valid type for this format.
      return true;

    default:
      // There is an expected type for this format, but the value of
      // `importAttributes.type` might not have been it.
      if (!ObjectPrototypeHasOwnProperty(importAttributes, 'type')) {
        // `type` wasn't specified at all.
        throw new codes.ERR_IMPORT_ATTRIBUTE_MISSING(`Module "${url}" needs an import attribute of "type: ${validType}"`);
      }
      return handleInvalidType(url, importAttributes.type);
  }
}

/** Throws the correct error depending on what's wrong with the type attribute. */
function handleInvalidType(url: string, type: unknown): never {
  // `type` might have not been a string.
  validateString(type, 'type');

  // `type` might not have been one of the types we understand.
  if (!ArrayPrototypeIncludes(supportedTypeAttributes, type)) {
    throw unsupported('type', type, url);
  }

  // `type` was the wrong value for this format.
  throw new codes.ERR_IMPORT_ATTRIBUTE_TYPE_INCOMPATIBLE(`Module "${url}" is not of type "${type}"`);
}
