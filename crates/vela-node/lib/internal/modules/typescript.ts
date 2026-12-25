// Ported from Node.js v26.12.1, lib/internal/modules/typescript.js (MIT: see
// crates/vela-node/LICENSE): `module.stripTypeScriptTypes`. Vela: its compiler blanks the types
// (vela-front's strip.rs), as amaro does in Node; it reads the program's own files itself.

import { codes } from 'node:internal/errors';
import { emitExperimentalWarning, kEmptyObject } from 'node:internal/util';
import { validateObject, validateOneOf, validateString } from 'node:internal/validators';
import { stripTypes } from 'vela:eval';

const { ERR_INVALID_TYPESCRIPT_SYNTAX, ERR_UNSUPPORTED_TYPESCRIPT_SYNTAX } = codes;

export interface StripOptions {
  mode?: 'strip';
  sourceMap?: false;
  sourceUrl?: string;
}

/** Performs type-stripping to TypeScript source code internally. */
function processTypeScriptCode(code: string, filename: string): string {
  const { 0: transformed, 1: problem, 2: line, 3: snippet } = stripTypes(code);
  if (problem !== undefined) {
    const error = transformed === 'UnsupportedSyntax' ?
      new ERR_UNSUPPORTED_TYPESCRIPT_SYNTAX(problem) : new ERR_INVALID_TYPESCRIPT_SYNTAX(problem);
    error.stack = `${filename}:${line}\n${snippet}\n${error.stack}`;
    throw error;
  }
  return filename ? `${transformed}\n\n//# sourceURL=${filename}` : transformed;
}

/** Performs type-stripping to TypeScript source code. */
export function stripTypeScriptTypes(code: string, options: StripOptions = kEmptyObject): string {
  emitExperimentalWarning('stripTypeScriptTypes');
  validateString(code, 'code');
  validateObject(options, 'options');

  const { mode = 'strip', sourceMap = false, sourceUrl = '' } = options;
  validateOneOf(mode, 'options.mode', ['strip']);
  validateString(sourceUrl, 'options.sourceUrl');
  validateOneOf(sourceMap, 'options.sourceMap', [false, undefined]);
  return processTypeScriptCode(code, sourceUrl);
}
