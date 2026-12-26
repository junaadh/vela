// Ported from Node.js v26.12.1, lib/internal/main/check_syntax.js (MIT: see crates/vela-node/LICENSE).
// `-c` and `--check`: the program's syntax is checked, and it does not run. It runs after
// what `--require` names, as the main scripts of Node do.

import { getOptionValue } from 'node:internal/options';
import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { Module } from 'node:internal/modules/cjs/loader';
import { defaultResolve } from 'node:internal/modules/esm/resolve';
import { defaultGetFormatWithoutErrors } from 'node:internal/modules/esm/get_format';
import { ModuleWrap } from 'node:internal/modules/module_wrap';
import { URL, pathToFileURL } from 'node:internal/url';
import { compileWrapper } from 'vela:eval';

const { ArrayPrototypePush, ArrayPrototypeJoin } = primordials;

function readStdin(callback: (code: string) => void): void {
  const chunks: string[] = [];
  process.stdin.setEncoding('utf8');
  process.stdin.on('data', (chunk: string) => ArrayPrototypePush(chunks, chunk));
  process.stdin.on('end', () => callback(ArrayPrototypeJoin(chunks, '')));
}

/** The error gets the line it is at, above its stack, as where a module is compiled to run. */
function checkSyntax(source: string, filename: string): void {
  try {
    parse(source, filename);
  } catch (error) {
    internalBinding('util').decorateErrorStack(error as object);
    throw error;
  }
}

function parse(source: string, filename: string): void {
  let format: string | null | undefined;
  if (filename === '[stdin]' || filename === '[eval]') {
    const type = getOptionValue('--input-type') as string;
    format = type === 'module' || type === 'module-typescript' ? type : type === 'commonjs-typescript' ? type : 'commonjs';
  } else {
    const { url } = defaultResolve(pathToFileURL(filename).toString());
    format = defaultGetFormatWithoutErrors(new URL(url));
  }

  if (format === 'module' || format === 'module-typescript') {
    new ModuleWrap(filename, undefined, source, 0, 0);
    return;
  }

  // A file with no format of its own is a module if it only parses as one, which
  // compileWrapper says by giving nothing back.
  if (compileWrapper(source, filename, format ?? '') === undefined) {
    new ModuleWrap(filename, undefined, source, 0, 0);
  }
}

const main = process.argv[1];
if (main && main !== '-') {
  // Expand process.argv[1] into a full path.
  process.argv[1] = resolve(main);
  const filename = Module._resolveFilename(process.argv[1], null) as string;
  checkSyntax(readFileSync(filename, 'utf-8') as string, filename);
} else {
  readStdin((code) => checkSyntax(code, '[stdin]'));
}
