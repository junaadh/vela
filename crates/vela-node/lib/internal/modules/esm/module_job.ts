// From Node's lib/internal/modules/esm/module_job.js: the graphs themselves are linked and run by
// the compiler and the prelude (vela-front's `builtins/modules.ts`).

import { readFileSync } from 'node:fs';
import { resolve } from 'node:internal/modules/esm/resolve';
import { fileURLToPath, pathToFileURL } from 'node:internal/url';
import { moduleRequests, packageScope, topLevelAwaits } from 'vela:eval';

const {
  ArrayPrototypeFind,
  ArrayPrototypePush,
  Number,
  RegExpPrototypeExec,
  SafeSet,
  StringPrototypeEndsWith,
  StringPrototypeRepeat,
  StringPrototypeReplace,
  StringPrototypeStartsWith,
  ReferenceError,
} = primordials;

const CJSGlobalLike = [
  'require',
  'module',
  'exports',
  '__filename',
  '__dirname',
];
const findCommonJSGlobalLikeNotDefinedError = (errorMessage: string) =>
  ArrayPrototypeFind(CJSGlobalLike, (globalLike: string) => errorMessage === `${globalLike} is not defined`);

/** As in Node, the new message is in the stack too. */
function setMessage(e: Error, message: string): void {
  const { message: old, stack } = e;
  e.message = message;
  if (typeof stack === 'string') {
    e.stack = StringPrototypeReplace(stack, old, () => message);
  }
}

/** Tells in `e`, what the module at `url` failed with, why code written as CommonJS did. */
export function explainCommonJSGlobalLikeNotDefinedError(e: unknown, url: string, hasTopLevelAwait: boolean): void {
  if (!(e instanceof ReferenceError)) { return; }
  const notDefinedGlobalLike = findCommonJSGlobalLikeNotDefinedError(e.message);
  if (notDefinedGlobalLike === undefined) { return; }

  if (hasTopLevelAwait) {
    let advice = '';
    switch (notDefinedGlobalLike) {
      case 'require':
        advice = 'replace require() with import';
        break;
      case 'module':
      case 'exports':
        advice = 'use export instead of module.exports/exports';
        break;
      case '__filename':
        advice = 'use import.meta.filename instead';
        break;
      case '__dirname':
        advice = 'use import.meta.dirname instead';
        break;
    }

    setMessage(e, `Cannot determine intended module format because both '${notDefinedGlobalLike}' and top-level await are present. If the code is intended to be CommonJS, wrap await in an async function. If the code is intended to be an ES module, ${advice}.`);
    (e as Error & { code?: string }).code = 'ERR_AMBIGUOUS_MODULE_SYNTAX';
    return;
  }

  let message = `${e.message} in ES module scope`;
  if (notDefinedGlobalLike === 'require') {
    message += ', you can use import instead';
  }
  if (StringPrototypeStartsWith(url, 'file://') && RegExpPrototypeExec(/\.js(\?[^#]*)?(#.*)?$/, url) !== null) {
    const { 0: pjsonPath, 1: type } = packageScope(fileURLToPath(url));
    if (type === 'module') {
      message +=
        '\nThis file is being treated as an ES module because it has a ' +
        `'.js' file extension and '${pjsonPath}' contains ` +
        '"type": "module". To treat it as a CommonJS script, rename it ' +
        'to use the \'.cjs\' file extension.';
    }
  }
  setMessage(e, message);
}

export interface AwaitLocation {
  __proto__: null;
  url: string;
  line: number;
  column: number;
  sourceLine: string;
}

/** Where the modules that `require` of the file loads await at their top level: its own first,
 * then those of what it imports, and so on. */
export function findTopLevelAwaits(filename: string): AwaitLocation[] {
  const locations: AwaitLocation[] = [];
  const first = pathToFileURL(filename).href;
  const seen = new SafeSet<string>([first]);
  const waiting = [first];
  for (let i = 0; i < waiting.length; i++) {
    const url = waiting[i];
    const path = fileURLToPath(url);
    const format = StringPrototypeEndsWith(path, 'ts') || StringPrototypeEndsWith(path, 'tsx') ? 'typescript' : '';
    const source = readFileSync(path, 'utf8') as string;
    const requests = moduleRequests(url, format, source);
    // A CommonJS module's own are no part of the graph.
    if (requests === undefined) { continue; }
    const places = topLevelAwaits(url, format, source);
    for (let at = 0; at < places.length; at += 3) {
      ArrayPrototypePush(locations, {
        __proto__: null, url, line: Number(places[at]), column: Number(places[at + 1]), sourceLine: places[at + 2],
      });
    }
    for (let at = 0; at < requests.length; at += 2) {
      if (requests[at + 1] === 'text') { continue; }
      const next = resolve(requests[at], url, requests[at + 1]);
      if (StringPrototypeStartsWith(next, 'file:') && !seen.has(next)) {
        seen.add(next);
        ArrayPrototypePush(waiting, next);
      }
    }
  }
  return locations;
}

/** What Node prints of them before the error. */
export function showTopLevelAwaits(locations: readonly AwaitLocation[]): string {
  let shown = '';
  for (let i = 0; i < locations.length; i++) {
    const { url, line, column, sourceLine } = locations[i];
    shown += `${fileURLToPath(url)}:${line}\n\n${sourceLine}\n${StringPrototypeRepeat(' ', column - 1)}^\n\n`;
  }
  return shown;
}
