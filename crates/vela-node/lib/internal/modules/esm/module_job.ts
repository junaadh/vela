// From Node's lib/internal/modules/esm/module_job.js: the graphs themselves are linked and run by
// the compiler and the prelude (vela-front's `builtins/modules.ts`).

import { fileURLToPath } from 'node:internal/url';
import { packageScope } from 'vela:eval';

const {
  ArrayPrototypeFind,
  RegExpPrototypeExec,
  StringPrototypeReplace,
  StringPrototypeStartsWith,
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
