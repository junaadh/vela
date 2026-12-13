// Ported from Node.js v26.12.1, lib/readline/promises.js (MIT: see crates/vela-node/LICENSE).
// The code is Node's; Vela's changes are types, ES module imports and exports in place of
// `require` and `module.exports`.

const {
  Promise,
} = primordials;
// A unique symbol keeps its type only in a binding that declares it.
const SymbolDispose: typeof Symbol.dispose = primordials.SymbolDispose;

import {
  Readline,
} from 'node:internal/readline/promises';

import {
  Interface as _Interface,
  kQuestion,
  kQuestionCancel,
  kQuestionReject,
  type Completer,
  type InterfaceOptions,
  type QuestionCallback,
  type ReadlineInput,
  type ReadlineOutput,
} from 'node:internal/readline/interface';

import {
  AbortError,
} from 'node:internal/errors';
import { validateAbortSignal } from 'node:internal/validators';
import type { AbortSignal } from 'node:internal/abort_controller';

import {
  kEmptyObject,
} from 'node:internal/util';
let addAbortListener: typeof import('node:internal/events/abort_listener').addAbortListener | undefined;

/** Options accepted by `rl.question(query, options)`. */
export interface QuestionOptions {
  signal?: AbortSignal;
}

class Interface extends _Interface {
  question(query: string, options: QuestionOptions = kEmptyObject): Promise<string> {
    return new Promise((resolve, reject) => {
      let cb: QuestionCallback = resolve;

      if (options?.signal) {
        validateAbortSignal(options.signal, 'options.signal');
        if (options.signal.aborted) {
          return reject(
            new AbortError(undefined, { cause: options.signal.reason }));
        }

        const onAbort = () => {
          this[kQuestionCancel]();
          reject(new AbortError(undefined, { cause: options.signal!.reason }));
        };
        addAbortListener ??= (require('node:internal/events/abort_listener') as typeof import('node:internal/events/abort_listener')).addAbortListener;
        const disposable = addAbortListener(options.signal, onAbort);

        cb = (answer: string) => {
          disposable[SymbolDispose]();
          resolve(answer);
        };
      }

      this[kQuestionReject] = reject;

      this[kQuestion](query, cb);
    });
  }
}

function createInterface(
  input: ReadlineInput | InterfaceOptions,
  output?: ReadlineOutput | null,
  completer?: Completer,
  terminal?: boolean,
): Interface {
  return new Interface(input, output, completer, terminal);
}

const readlinePromises = {
  Interface,
  Readline,
  createInterface,
};

// Vela: Node's ES module facade for a built-in, written out: `module.exports` as the
// default and `"module.exports"` export, and each of its properties by name.
export default readlinePromises;
export { readlinePromises as 'module.exports' };
export {
  Interface,
  Readline,
  createInterface,
};
