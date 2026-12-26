// Copyright Joyent, Inc. and other Node contributors.
//
// Permission is hereby granted, free of charge, to any person obtaining a
// copy of this software and associated documentation files (the
// "Software"), to deal in the Software without restriction, including
// without limitation the rights to use, copy, modify, merge, publish,
// distribute, sublicense, and/or sell copies of the Software, and to permit
// persons to whom the Software is furnished to do so, subject to the
// following conditions:
//
// The above copyright notice and this permission notice shall be included
// in all copies or substantial portions of the Software.
//
// THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS
// OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF
// MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN
// NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM,
// DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR
// OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE
// USE OR OTHER DEALINGS IN THE SOFTWARE.

// Ported from Node.js v26.12.1, lib/readline.js (MIT: see crates/vela-node/LICENSE).
// The code is Node's; Vela's changes are types, ES module imports and exports in place of
// `require` and `module.exports`.

const {
  DateNow,
  FunctionPrototypeBind,
  FunctionPrototypeCall,
  ObjectDefineProperties,
  ObjectSetPrototypeOf,
  Promise,
  PromiseReject,
  StringPrototypeSlice,
  Boolean,
} = primordials;
// A unique symbol keeps its type only in a binding that declares it.
const SymbolDispose: typeof Symbol.dispose = primordials.SymbolDispose;

import {
  clearLine,
  clearScreenDown,
  cursorTo,
  moveCursor,
} from 'node:internal/readline/callbacks';
import emitKeypressEvents from 'node:internal/readline/emitKeypressEvents';
import promises, { type QuestionOptions } from 'node:readline/promises';

import {
  AbortError,
} from 'node:internal/errors';
import {
  inspect,
} from 'node:internal/util/inspect';
import {
  kEmptyObject,
  promisify,
} from 'node:internal/util';
import { validateAbortSignal } from 'node:internal/validators';
import type { Key } from 'node:internal/readline/utils';
import type { StringDecoder } from 'node:string_decoder';

import {
  Interface as _Interface,
  InterfaceConstructor,
  kAddHistory,
  kDecoder,
  kDeleteLeft,
  kDeleteLineLeft,
  kDeleteLineRight,
  kDeleteRight,
  kDeleteWordLeft,
  kDeleteWordRight,
  kGetDisplayPos,
  kHistoryNext,
  kHistoryPrev,
  kInsertString,
  kLine,
  kLine_buffer,
  kMoveCursor,
  kNormalWrite,
  kOldPrompt,
  kOnLine,
  kPreviousKey,
  kPrompt,
  kQuestion,
  kQuestionCallback,
  kQuestionCancel,
  kRefreshLine,
  kSawKeyPress,
  kSawReturnAt,
  kSetRawMode,
  kTabComplete,
  kTabCompleter,
  kTtyWrite,
  kWordLeft,
  kWordRight,
  kWriteToOutput,
  type CallbackCompleter,
  type Completer,
  type CompleterCallback,
  type CursorPos,
  type InterfaceOptions,
  type QuestionCallback,
  type ReadlineInput,
  type ReadlineOutput,
  type SyncCompleter,
} from 'node:internal/readline/interface';
let addAbortListener: typeof import('node:internal/events/abort_listener').addAbortListener | undefined;

const kPromisifyCustom: typeof promisify.custom = promisify.custom;

/** `Interface.prototype.question` with its `util.promisify.custom` implementation. */
export interface QuestionMethod {
  (this: Interface, query: string, callback: QuestionCallback): void;
  (this: Interface, query: string, options: QuestionOptions, callback: QuestionCallback): void;
  (this: Interface, query: string, options?: QuestionOptions | QuestionCallback | null, cb?: QuestionCallback): void;
  [kPromisifyCustom]: (this: Interface, query: string, options?: QuestionOptions | null) => Promise<string>;
}

/** Legacy `node:readline` `Interface`, with callback `question` and underscore aliases. */
export interface Interface extends _Interface {
  question: QuestionMethod;

  _setRawMode(mode: boolean): boolean | undefined;
  _onLine(line: string): void;
  _writeToOutput(stringToWrite: string): void;
  _addHistory(): string;
  _refreshLine(): void;
  _normalWrite(b?: string | ArrayBufferView | null): void;
  _insertString(c: string): void;
  _tabComplete(lastKeypressWasTab: boolean | null): void;
  _wordLeft(): void;
  _wordRight(): void;
  _deleteLeft(): void;
  _deleteRight(): void;
  _deleteWordLeft(): void;
  _deleteWordRight(): void;
  _deleteLineLeft(): void;
  _deleteLineRight(): void;
  _line(): void;
  _historyNext(): void;
  _historyPrev(): void;
  _getDisplayPos(str: string): CursorPos;
  _getCursorPos(): CursorPos;
  _moveCursor(dx: number): void;
  _ttyWrite(s?: string | ArrayBufferView | null, key?: Key): void;

  _decoder: InstanceType<typeof StringDecoder>;
  _line_buffer: string;
  _oldPrompt: string;
  _previousKey: Key | null;
  _prompt: string;
  _questionCallback: QuestionCallback | null;
  _sawKeyPress: boolean;
  _sawReturnAt: number;
}

/** Constructor and callable form of `readline.Interface`. */
export interface ReadlineInterfaceConstructor extends Omit<typeof _Interface, 'prototype'> {
  new (
    input: ReadlineInput | InterfaceOptions,
    output?: ReadlineOutput | null,
    completer?: Completer,
    terminal?: boolean,
  ): Interface;
  (
    this: unknown,
    input: ReadlineInput | InterfaceOptions,
    output?: ReadlineOutput | null,
    completer?: Completer,
    terminal?: boolean,
  ): Interface;
  readonly prototype: Interface;
}

function isInterfaceOptions(value: ReadlineInput | InterfaceOptions): value is InterfaceOptions {
  return (typeof value === 'object' || typeof value === 'function') &&
    value !== null &&
    'input' in value &&
    Boolean(value.input);
}

// Vela: an anonymous function expression (named `Interface` by its binding), typed as the
// constructor it is.
const Interface: ReadlineInterfaceConstructor = function(
  this: Interface | unknown,
  input: ReadlineInput | InterfaceOptions,
  output?: ReadlineOutput | null,
  completer?: Completer,
  terminal?: boolean,
): Interface | void {
  if (!(this instanceof Interface)) {
    return new Interface(input, output, completer, terminal);
  }

  if (isInterfaceOptions(input) &&
      typeof input.completer === 'function' && input.completer.length !== 2) {
    const { completer } = input;
    input.completer = (v: string, cb: CompleterCallback) => cb(null, (completer as SyncCompleter)(v));
  } else if (typeof completer === 'function' && completer.length !== 2) {
    const realCompleter = completer;
    completer = (v: string, cb: CompleterCallback) => cb(null, (realCompleter as SyncCompleter)(v));
  }

  FunctionPrototypeCall(InterfaceConstructor, this,
                        input, output, completer, terminal);

  // Reading process.env is expensive and _ttyWrite is only used in
  // terminal mode, so only check for a dumb terminal when relevant.
  if (this.terminal && process.env.TERM === 'dumb') {
    this._ttyWrite = FunctionPrototypeBind(_ttyWriteDumb, this);
  }
} as ReadlineInterfaceConstructor;

ObjectSetPrototypeOf(Interface.prototype, _Interface.prototype);
ObjectSetPrototypeOf(Interface, _Interface);

/**
 * Displays `query` by writing it to the `output`.
 * @param {string} query
 * @param {{ signal?: AbortSignal; }} [options]
 * @param {Function} cb
 * @returns {void}
 */
const question: QuestionMethod = function question(
  this: Interface,
  query: string,
  options?: QuestionOptions | QuestionCallback | null,
  cb?: QuestionCallback,
): void {
  cb = typeof options === 'function' ? options : cb;
  let opts: QuestionOptions;
  if (options === null || typeof options !== 'object') {
    opts = kEmptyObject;
  } else {
    opts = options;
  }

  if (opts.signal) {
    validateAbortSignal(opts.signal, 'options.signal');
    if (opts.signal.aborted) {
      return;
    }

    const onAbort = () => {
      this[kQuestionCancel]();
    };
    addAbortListener ??= (require('node:internal/events/abort_listener') as typeof import('node:internal/events/abort_listener')).addAbortListener;
    const disposable = addAbortListener(opts.signal, onAbort);
    const originalCb = cb;
    cb = typeof originalCb === 'function' ? (answer: string) => {
      disposable[SymbolDispose]();
      return originalCb(answer);
    } : disposable[SymbolDispose];
  }

  if (typeof cb === 'function') {
    this[kQuestion](query, cb);
  }
} as QuestionMethod;
question[promisify.custom] = function question(
  this: Interface,
  query: string,
  options?: QuestionOptions | null,
): Promise<string> {
  let opts: QuestionOptions;
  if (options === null || typeof options !== 'object') {
    opts = kEmptyObject;
  } else {
    opts = options;
  }

  if (opts.signal?.aborted) {
    return PromiseReject(
      new AbortError(undefined, { cause: opts.signal.reason }));
  }

  return new Promise((resolve, reject) => {
    let cb: QuestionCallback = resolve;

    if (opts.signal) {
      const onAbort = () => {
        reject(new AbortError(undefined, { cause: opts.signal!.reason }));
      };
      addAbortListener ??= (require('node:internal/events/abort_listener') as typeof import('node:internal/events/abort_listener')).addAbortListener;
      const disposable = addAbortListener(opts.signal, onAbort);
      cb = (answer: string) => {
        disposable[SymbolDispose]();
        resolve(answer);
      };
    }

    this.question(query, opts, cb);
  });
};
Interface.prototype.question = question;

/**
 * Creates a new `readline.Interface` instance.
 * @param {Readable | {
 *   input: Readable;
 *   output: Writable;
 *   completer?: Function;
 *   terminal?: boolean;
 *   history?: string[];
 *   historySize?: number;
 *   removeHistoryDuplicates?: boolean;
 *   prompt?: string;
 *   crlfDelay?: number;
 *   escapeCodeTimeout?: number;
 *   tabSize?: number;
 *   signal?: AbortSignal;
 *   }} input
 * @param {Writable} [output]
 * @param {Function} [completer]
 * @param {boolean} [terminal]
 * @returns {Interface}
 */
function createInterface(
  input: ReadlineInput | InterfaceOptions,
  output?: ReadlineOutput | null,
  completer?: Completer,
  terminal?: boolean,
): Interface {
  return new Interface(input, output, completer, terminal);
}

ObjectDefineProperties(Interface.prototype, {
  // Redirect internal prototype methods to the underscore notation for backward
  // compatibility.
  [kSetRawMode]: {
    __proto__: null,
    get(this: Interface) {
      return this._setRawMode;
    },
  },
  [kOnLine]: {
    __proto__: null,
    get(this: Interface) {
      return this._onLine;
    },
  },
  [kWriteToOutput]: {
    __proto__: null,
    get(this: Interface) {
      return this._writeToOutput;
    },
  },
  [kAddHistory]: {
    __proto__: null,
    get(this: Interface) {
      return this._addHistory;
    },
  },
  [kRefreshLine]: {
    __proto__: null,
    get(this: Interface) {
      return this._refreshLine;
    },
  },
  [kNormalWrite]: {
    __proto__: null,
    get(this: Interface) {
      return this._normalWrite;
    },
  },
  [kInsertString]: {
    __proto__: null,
    get(this: Interface) {
      return this._insertString;
    },
  },
  [kTabComplete]: {
    __proto__: null,
    get(this: Interface) {
      return this._tabComplete;
    },
  },
  [kWordLeft]: {
    __proto__: null,
    get(this: Interface) {
      return this._wordLeft;
    },
  },
  [kWordRight]: {
    __proto__: null,
    get(this: Interface) {
      return this._wordRight;
    },
  },
  [kDeleteLeft]: {
    __proto__: null,
    get(this: Interface) {
      return this._deleteLeft;
    },
  },
  [kDeleteRight]: {
    __proto__: null,
    get(this: Interface) {
      return this._deleteRight;
    },
  },
  [kDeleteWordLeft]: {
    __proto__: null,
    get(this: Interface) {
      return this._deleteWordLeft;
    },
  },
  [kDeleteWordRight]: {
    __proto__: null,
    get(this: Interface) {
      return this._deleteWordRight;
    },
  },
  [kDeleteLineLeft]: {
    __proto__: null,
    get(this: Interface) {
      return this._deleteLineLeft;
    },
  },
  [kDeleteLineRight]: {
    __proto__: null,
    get(this: Interface) {
      return this._deleteLineRight;
    },
  },
  [kLine]: {
    __proto__: null,
    get(this: Interface) {
      return this._line;
    },
  },
  [kHistoryNext]: {
    __proto__: null,
    get(this: Interface) {
      return this._historyNext;
    },
  },
  [kHistoryPrev]: {
    __proto__: null,
    get(this: Interface) {
      return this._historyPrev;
    },
  },
  [kGetDisplayPos]: {
    __proto__: null,
    get(this: Interface) {
      return this._getDisplayPos;
    },
  },
  [kMoveCursor]: {
    __proto__: null,
    get(this: Interface) {
      return this._moveCursor;
    },
  },
  [kTtyWrite]: {
    __proto__: null,
    get(this: Interface) {
      return this._ttyWrite;
    },
  },

  // Defining proxies for the internal instance properties for backward
  // compatibility.
  _decoder: {
    __proto__: null,
    get(this: Interface): InstanceType<typeof StringDecoder> {
      return this[kDecoder];
    },
    set(this: Interface, value: InstanceType<typeof StringDecoder>) {
      this[kDecoder] = value;
    },
  },
  _line_buffer: {
    __proto__: null,
    get(this: Interface): string {
      return this[kLine_buffer];
    },
    set(this: Interface, value: string) {
      this[kLine_buffer] = value;
    },
  },
  _oldPrompt: {
    __proto__: null,
    get(this: Interface): string {
      return this[kOldPrompt];
    },
    set(this: Interface, value: string) {
      this[kOldPrompt] = value;
    },
  },
  _previousKey: {
    __proto__: null,
    get(this: Interface): Key | null {
      return this[kPreviousKey];
    },
    set(this: Interface, value: Key | null) {
      this[kPreviousKey] = value;
    },
  },
  _prompt: {
    __proto__: null,
    get(this: Interface): string {
      return this[kPrompt];
    },
    set(this: Interface, value: string) {
      this[kPrompt] = value;
    },
  },
  _questionCallback: {
    __proto__: null,
    get(this: Interface): QuestionCallback | null {
      return this[kQuestionCallback];
    },
    set(this: Interface, value: QuestionCallback | null) {
      this[kQuestionCallback] = value;
    },
  },
  _sawKeyPress: {
    __proto__: null,
    get(this: Interface): boolean {
      return this[kSawKeyPress];
    },
    set(this: Interface, value: boolean) {
      this[kSawKeyPress] = value;
    },
  },
  _sawReturnAt: {
    __proto__: null,
    get(this: Interface): number {
      return this[kSawReturnAt];
    },
    set(this: Interface, value: number) {
      this[kSawReturnAt] = value;
    },
  },
});

// Make internal methods public for backward compatibility.
Interface.prototype._setRawMode = _Interface.prototype[kSetRawMode];
Interface.prototype._onLine = _Interface.prototype[kOnLine];
Interface.prototype._writeToOutput = _Interface.prototype[kWriteToOutput];
Interface.prototype._addHistory = _Interface.prototype[kAddHistory];
Interface.prototype._refreshLine = _Interface.prototype[kRefreshLine];
Interface.prototype._normalWrite = _Interface.prototype[kNormalWrite];
Interface.prototype._insertString = _Interface.prototype[kInsertString];
Interface.prototype._tabComplete = function(this: Interface, lastKeypressWasTab: boolean | null): void {
  // Overriding parent method because `this.completer` in the legacy
  // implementation takes a callback instead of being an async function.
  this.pause();
  const string = StringPrototypeSlice(this.line, 0, this.cursor);
  (this.completer as CallbackCompleter)(string, (err, value) => {
    this.resume();

    if (err) {
      this._writeToOutput(`Tab completion error: ${inspect(err)}`);
      return;
    }

    this[kTabCompleter](lastKeypressWasTab, value!);
  });
};
Interface.prototype._wordLeft = _Interface.prototype[kWordLeft];
Interface.prototype._wordRight = _Interface.prototype[kWordRight];
Interface.prototype._deleteLeft = _Interface.prototype[kDeleteLeft];
Interface.prototype._deleteRight = _Interface.prototype[kDeleteRight];
Interface.prototype._deleteWordLeft = _Interface.prototype[kDeleteWordLeft];
Interface.prototype._deleteWordRight = _Interface.prototype[kDeleteWordRight];
Interface.prototype._deleteLineLeft = _Interface.prototype[kDeleteLineLeft];
Interface.prototype._deleteLineRight = _Interface.prototype[kDeleteLineRight];
Interface.prototype._line = _Interface.prototype[kLine];
Interface.prototype._historyNext = _Interface.prototype[kHistoryNext];
Interface.prototype._historyPrev = _Interface.prototype[kHistoryPrev];
Interface.prototype._getDisplayPos = _Interface.prototype[kGetDisplayPos];
Interface.prototype._getCursorPos = _Interface.prototype.getCursorPos;
Interface.prototype._moveCursor = _Interface.prototype[kMoveCursor];
Interface.prototype._ttyWrite = _Interface.prototype[kTtyWrite];

function _ttyWriteDumb(this: Interface, s?: string | ArrayBufferView | null, key?: Key): void {
  key ||= kEmptyObject;
  if (key.name === 'escape') return;

  if (this[kSawReturnAt] && key.name !== 'enter')
    this[kSawReturnAt] = 0;

  if (key.ctrl) {
    if (key.name === 'c') {
      if (this.listenerCount('SIGINT') > 0) {
        this.emit('SIGINT');
      } else {
        // This readline instance is finished
        this.close();
      }

      return;
    } else if (key.name === 'd') {
      this.close();
      return;
    }
  }

  switch (key.name) {
    case 'return':  // Carriage return, i.e. \r
      this[kSawReturnAt] = DateNow();
      this._line();
      break;

    case 'enter':
      // When key interval > crlfDelay
      if (this[kSawReturnAt] === 0 ||
          DateNow() - this[kSawReturnAt] > this.crlfDelay) {
        this._line();
      }
      this[kSawReturnAt] = 0;
      break;

    default:
      if (typeof s === 'string' && s) {
        this.line += s;
        this.cursor += s.length;
        this._writeToOutput(s);
      }
  }
}

const readlineExports = {
  Interface,
  clearLine,
  clearScreenDown,
  createInterface,
  cursorTo,
  emitKeypressEvents,
  moveCursor,
  promises,
};

// Vela: Node's ES module facade for a built-in, written out: `module.exports` as the
// default and `"module.exports"` export, and each of its properties by name.
export default readlineExports;
export { readlineExports as 'module.exports' };
export {
  Interface,
  clearLine,
  clearScreenDown,
  createInterface,
  cursorTo,
  emitKeypressEvents,
  moveCursor,
  promises,
};
