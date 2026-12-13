// Ported from Node.js v26.12.1, lib/internal/repl/history.js (MIT: see crates/vela-node/LICENSE).
// The code is Node's; Vela's changes are types, ES module imports and exports in place of
// `require` and `module.exports`, and node:fs, which is required when the history file
// is first opened rather than when the module loads. Vela has no permission model, so
// `[kHasWritePermission]` is always true (Node's `permission.isEnabled()` is false).

const {
  ArrayPrototypeIndexOf,
  ArrayPrototypeJoin,
  ArrayPrototypePop,
  ArrayPrototypePushApply,
  ArrayPrototypeShift,
  ArrayPrototypeSplice,
  ArrayPrototypeUnshift,
  Boolean,
  RegExpPrototypeSymbolSplit,
  StringPrototypeStartsWith,
  StringPrototypeTrim,
  Symbol,
} = primordials;

import { validateNumber, validateArray } from 'node:internal/validators';

import path from 'node:path';
import os from 'node:os';
import { debuglog } from 'node:internal/util/debuglog';
import { clearTimeout, setTimeout } from 'node:timers';
import {
  reverseString,
} from 'node:internal/readline/utils';
import type { EventEmitter } from 'node:events';

let debug: (...args: unknown[]) => void = debuglog('repl', (fn) => {
  debug = fn;
});

// The debounce is to guard against code pasted into the REPL.
const kDebounceHistoryMS = 15;
const kHistorySize = 30;

// Class fields
const kTimer: unique symbol = Symbol('_kTimer') as typeof kTimer;
const kWriting: unique symbol = Symbol('_kWriting') as typeof kWriting;
const kPending: unique symbol = Symbol('_kPending') as typeof kPending;
const kRemoveHistoryDuplicates: unique symbol = Symbol('_kRemoveHistoryDuplicates') as typeof kRemoveHistoryDuplicates;
const kHistoryHandle: unique symbol = Symbol('_kHistoryHandle') as typeof kHistoryHandle;
const kHistoryPath: unique symbol = Symbol('_kHistoryPath') as typeof kHistoryPath;
const kContext: unique symbol = Symbol('_kContext') as typeof kContext;
const kIsFlushing: unique symbol = Symbol('_kIsFlushing') as typeof kIsFlushing;
const kHistory: unique symbol = Symbol('_kHistory') as typeof kHistory;
const kSize: unique symbol = Symbol('_kSize') as typeof kSize;
const kIndex: unique symbol = Symbol('_kIndex') as typeof kIndex;

// Class methods
const kNormalizeLineEndings: unique symbol = Symbol('_kNormalizeLineEndings') as typeof kNormalizeLineEndings;
const kWriteToOutput: unique symbol = Symbol('_kWriteToOutput') as typeof kWriteToOutput;
const kOnLine: unique symbol = Symbol('_kOnLine') as typeof kOnLine;
const kOnExit: unique symbol = Symbol('_kOnExit') as typeof kOnExit;
const kInitializeHistory: unique symbol = Symbol('_kInitializeHistory') as typeof kInitializeHistory;
const kHandleHistoryInitError: unique symbol = Symbol('_kHandleHistoryInitError') as typeof kHandleHistoryInitError;
const kHasWritePermission: unique symbol = Symbol('_kHasWritePermission') as typeof kHasWritePermission;
const kValidateOptions: unique symbol = Symbol('_kValidateOptions') as typeof kValidateOptions;
const kResolveHistoryPath: unique symbol = Symbol('_kResolveHistoryPath') as typeof kResolveHistoryPath;
const kReplHistoryMessage: unique symbol = Symbol('_kReplHistoryMessage') as typeof kReplHistoryMessage;
const kFlushHistory: unique symbol = Symbol('_kFlushHistory') as typeof kFlushHistory;
const kGetHistoryPath: unique symbol = Symbol('_kGetHistoryPath') as typeof kGetHistoryPath;
const kCloseHandle: unique symbol = Symbol('_kCloseHandle') as typeof kCloseHandle;

/** What a `ReplHistory` keeps the history of: a readline interface (or a REPL). */
export interface ReplHistoryContext extends EventEmitter {
  line: string;
  readonly closed?: boolean;
  /** The size the history has when its options give none. */
  readonly historySize?: number;
  pause(): unknown;
  resume(): unknown;
  /** node:readline's (and the REPL's) older names for the interface's methods. */
  _historyPrev?: () => unknown;
  _writeToOutput?: (message: string) => void;
  _refreshLine?: () => void;
}

/** How a `ReplHistory` is set up (the REPL's and readline's history options). */
export interface ReplHistoryOptions {
  /** The file to keep the history in: '' keeps none; unset, ~/.node_repl_history. */
  filePath?: string;
  removeHistoryDuplicates?: boolean;
  size?: number;
  history?: string[];
  /** Given the context once the history file is read (or could not be). */
  onHistoryFileLoaded?: ReplHistoryReadyCallback;
}

/** Called once the history is ready, with no error (Node's REPL callback shape). */
export type ReplHistoryReadyCallback = (err: null, context: ReplHistoryContext) => unknown;

/** The part of node:fs/promises' FileHandle the history uses. */
interface HistoryFileHandle {
  close(): Promise<void>;
  truncate(len?: number): Promise<void>;
  write(data: string, position?: number | null, encoding?: string): Promise<unknown>;
}

/** The part of node:fs/promises the history uses. */
interface HistoryFsPromises {
  open(path: string, flags?: string, mode?: number): Promise<HistoryFileHandle>;
  readFile(path: string, encoding: 'utf8'): Promise<string>;
}

// Vela: node:fs is required the first time the history file is opened (Node requires it
// when the module loads); its `promises` is typed as far as the history uses it.
let fs: { readonly promises: HistoryFsPromises } | undefined;
function lazyFsPromises(): HistoryFsPromises {
  fs ??= { promises: require('node:fs').promises as HistoryFsPromises };
  return fs.promises;
}

class ReplHistory {
  [kHistoryPath]: string | undefined;
  [kContext]: ReplHistoryContext;
  [kTimer]: VelaTimeout | null;
  [kWriting]: boolean;
  [kPending]: boolean;
  [kRemoveHistoryDuplicates]: boolean;
  [kHistoryHandle]: HistoryFileHandle | null;
  [kIsFlushing]: boolean;
  [kSize]: number;
  [kHistory]: string[];
  [kIndex]: number;
  /** The context's own `_historyPrev`, while the history puts its message in its place. */
  historyPrev?: () => unknown;

  constructor(context: ReplHistoryContext, options: ReplHistoryOptions) {
    this[kValidateOptions](options);

    this[kHistoryPath] = ReplHistory[kGetHistoryPath](options);
    this[kContext] = context;
    this[kTimer] = null;
    this[kWriting] = false;
    this[kPending] = false;
    this[kRemoveHistoryDuplicates] = options.removeHistoryDuplicates || false;
    this[kHistoryHandle] = null;
    this[kIsFlushing] = false;
    this[kSize] = options.size ?? context.historySize ?? kHistorySize;
    this[kHistory] = options.history ?? [];
    this[kIndex] = -1;
  }

  initialize(onReadyCallback: ReplHistoryReadyCallback): unknown {
    // Empty string disables persistent history
    if (this[kHistoryPath] === '') {
      // Save a reference to the context's original _historyPrev
      this.historyPrev = this[kContext]._historyPrev;
      this[kContext]._historyPrev = this[kReplHistoryMessage].bind(this);
      return onReadyCallback(null, this[kContext]);
    }

    const resolvedPath = this[kResolveHistoryPath]();
    if (!resolvedPath) {
      ReplHistory[kWriteToOutput](
        this[kContext],
        '\nError: Could not get the home directory.\n' +
        'REPL session history will not be persisted.\n',
      );

      // Save a reference to the context's original _historyPrev
      this.historyPrev = this[kContext]._historyPrev;
      this[kContext]._historyPrev = this[kReplHistoryMessage].bind(this);
      return onReadyCallback(null, this[kContext]);
    }

    if (!this[kHasWritePermission]()) {
      ReplHistory[kWriteToOutput](
        this[kContext],
        '\nAccess to FileSystemWrite is restricted.\n' +
        'REPL session history will not be persisted.\n',
      );
      return onReadyCallback(null, this[kContext]);
    }

    this[kContext].pause();

    this[kInitializeHistory](onReadyCallback).catch((err: unknown) => {
      this[kHandleHistoryInitError](err, onReadyCallback);
    });
  }

  addHistory(isMultiline: boolean, lastCommandErrored: boolean | undefined): string {
    const line = this[kContext].line;

    if (line.length === 0) return '';

    // If the history is disabled then return the line
    if (this[kSize] === 0) return line;

    // If the trimmed line is empty then return the line
    if (StringPrototypeTrim(line).length === 0) return line;

    // This is necessary because each line would be saved in the history while creating
    // a new multiline, and we don't want that.
    if (isMultiline && this[kIndex] === -1) {
      ArrayPrototypeShift(this[kHistory]);
    } else if (lastCommandErrored) {
      // If the last command errored and we are trying to edit the history to fix it
      // remove the broken one from the history
      ArrayPrototypeShift(this[kHistory]);
    }

    const normalizedLine = ReplHistory[kNormalizeLineEndings](line, '\n', '\r');

    if (this[kHistory].length === 0 || this[kHistory][0] !== normalizedLine) {
      if (this[kRemoveHistoryDuplicates]) {
        // Remove older history line if identical to new one
        const dupIndex = ArrayPrototypeIndexOf(this[kHistory], normalizedLine);
        if (dupIndex !== -1) ArrayPrototypeSplice(this[kHistory], dupIndex, 1);
      }

      // Add the new line to the history
      ArrayPrototypeUnshift(this[kHistory], normalizedLine);

      // Only store so many
      if (this[kHistory].length > this[kSize])
        ArrayPrototypePop(this[kHistory]);
    }

    this[kIndex] = -1;

    const finalLine = isMultiline ? reverseString(this[kHistory][0]) : this[kHistory][0];

    // The listener could change the history object, possibly
    // to remove the last added entry if it is sensitive and should
    // not be persisted in the history, like a password
    // Emit history event to notify listeners of update
    this[kContext].emit('history', this[kHistory]);

    return finalLine;
  }

  canNavigateToNext(): boolean {
    return this[kIndex] > -1 && this[kHistory].length > 0;
  }

  navigateToNext(substringSearch: string | null): string | null {
    if (!this.canNavigateToNext()) {
      return null;
    }
    const search = substringSearch || '';
    let index = this[kIndex] - 1;

    while (
      index >= 0 &&
      (!StringPrototypeStartsWith(this[kHistory][index], search) ||
        this[kContext].line === this[kHistory][index])
    ) {
      index--;
    }

    this[kIndex] = index;

    if (index === -1) {
      return search;
    }

    return ReplHistory[kNormalizeLineEndings](this[kHistory][index], '\r', '\n');
  }

  canNavigateToPrevious(): boolean {
    return this[kHistory].length !== this[kIndex] && this[kHistory].length > 0;
  }

  navigateToPrevious(substringSearch: string | null = ''): string | null {
    if (!this.canNavigateToPrevious()) {
      return null;
    }
    const search = substringSearch || '';
    let index = this[kIndex] + 1;

    while (
      index < this[kHistory].length &&
      (!StringPrototypeStartsWith(this[kHistory][index], search) ||
        this[kContext].line === this[kHistory][index])
    ) {
      index++;
    }

    this[kIndex] = index;

    if (index === this[kHistory].length) {
      return search;
    }

    return ReplHistory[kNormalizeLineEndings](this[kHistory][index], '\r', '\n');
  }

  get size(): number { return this[kSize]; }
  get isFlushing(): boolean { return this[kIsFlushing]; }
  get history(): string[] { return this[kHistory]; }
  set history(value: string[]) { this[kHistory] = value; }
  get index(): number { return this[kIndex]; }
  set index(value: number) { this[kIndex] = value; }

  // Start private methods

  static [kGetHistoryPath](options: ReplHistoryOptions): string | undefined {
    let historyPath = options.filePath;
    if (typeof historyPath === 'string') {
      historyPath = StringPrototypeTrim(historyPath);
    }
    return historyPath;
  }

  static [kNormalizeLineEndings](line: string, from: string, to: string): string {
    // Multiline history entries are saved reversed
    // History is structured with the newest entries at the top
    // and the oldest at the bottom. Multiline histories, however, only occupy
    // one line in the history file. When loading multiline history with
    // an old node binary, the history will be saved in the old format.
    // This is why we need to reverse the multilines.
    // Reversing the multilines is necessary when adding / editing and displaying them
    return reverseString(line, from, to);
  }

  static [kWriteToOutput](context: ReplHistoryContext, message: string): void {
    if (typeof context._writeToOutput === 'function') {
      context._writeToOutput(message);
      if (typeof context._refreshLine === 'function') {
        context._refreshLine();
      }
    }
  }

  [kResolveHistoryPath](): string | null | undefined {
    if (!this[kHistoryPath]) {
      try {
        this[kHistoryPath] = path.join(os.homedir(), '.node_repl_history');
        return this[kHistoryPath];
      } catch (err) {
        debug((err as Error).stack);
        return null;
      }
    }
    return this[kHistoryPath];
  }

  [kHasWritePermission](): boolean {
    // Vela: no permission model (Node's `permission.isEnabled()` is false).
    return true;
  }

  [kValidateOptions](options: ReplHistoryOptions): void {
    if (typeof options.history !== 'undefined') {
      validateArray(options.history, 'history');
    }
    if (typeof options.size !== 'undefined') {
      validateNumber(options.size, 'size', 0);
    }
  }

  async [kInitializeHistory](onReadyCallback: ReplHistoryReadyCallback): Promise<unknown> {
    const fsPromises = lazyFsPromises();
    try {
      // Open and close file first to ensure it exists
      // History files are conventionally not readable by others
      // 0o0600 = read/write for owner only
      const hnd = await fsPromises.open(this[kHistoryPath]!, 'a+', 0o0600);
      await hnd.close();

      let data: string;
      try {
        data = await fsPromises.readFile(this[kHistoryPath]!, 'utf8');
      } catch (err) {
        return this[kHandleHistoryInitError](err, onReadyCallback);
      }

      const loadedHistory = data ?
        RegExpPrototypeSymbolSplit(/\r?\n+/, data, this[kSize]) :
        [];

      // Lines can be evaluated while the history file is still being read,
      // e.g. when the input stream does not support pausing. Such entries
      // are already in the in-memory history (newest first), so append the
      // persisted entries to them instead of discarding them.
      if (this[kHistory].length > 0) {
        ArrayPrototypePushApply(this[kHistory], loadedHistory);
        if (this[kHistory].length > this[kSize]) {
          ArrayPrototypeSplice(this[kHistory], this[kSize]);
        }
      } else {
        this[kHistory] = loadedHistory;
      }

      validateArray(this[kHistory], 'history');

      const handle = await fsPromises.open(this[kHistoryPath]!, 'r+');
      this[kHistoryHandle] = handle;

      await handle.truncate(0);

      this[kContext].on('line', this[kOnLine].bind(this));
      this[kContext].once('exit', this[kOnExit].bind(this));

      this[kContext].once('flushHistory', () => {
        if (!this[kContext].closed) {
          this[kContext].resume();
          onReadyCallback(null, this[kContext]);
        }
      });

      await this[kFlushHistory]();
    } catch (err) {
      await this[kCloseHandle]();
      return this[kHandleHistoryInitError](err, onReadyCallback);
    }
  }

  [kHandleHistoryInitError](err: unknown, onReadyCallback: ReplHistoryReadyCallback): unknown {
    // Cannot open history file.
    // Don't crash, just don't persist history.
    ReplHistory[kWriteToOutput](
      this[kContext],
      '\nError: Could not open history file.\n' +
      'REPL session history will not be persisted.\n',
    );
    debug((err as Error | undefined)?.stack);

    // Save a reference to the context's original _historyPrev
    this.historyPrev = this[kContext]._historyPrev;
    this[kContext]._historyPrev = this[kReplHistoryMessage].bind(this);
    this[kContext].resume();
    return onReadyCallback(null, this[kContext]);
  }

  [kOnLine](): void {
    this[kIsFlushing] = true;

    if (this[kTimer]) {
      clearTimeout(this[kTimer]);
    }

    this[kTimer] = setTimeout(() => this[kFlushHistory](), kDebounceHistoryMS);
  }

  async [kFlushHistory](): Promise<void> {
    this[kTimer] = null;
    if (this[kWriting]) {
      this[kPending] = true;
      return;
    }

    this[kWriting] = true;
    const historyData = ArrayPrototypeJoin(this[kHistory], '\n');

    try {
      await this[kHistoryHandle]!.write(historyData, 0, 'utf8');
      this[kWriting] = false;

      if (this[kPending]) {
        this[kPending] = false;
        this[kOnLine]();
      } else {
        this[kIsFlushing] = Boolean(this[kTimer]);
        if (!this[kIsFlushing]) {
          this[kContext].emit('flushHistory');
        }
      }
    } catch (err) {
      this[kWriting] = false;
      debug('Error writing history file:', err);
    }
  }

  async [kOnExit](): Promise<void> {
    if (this[kIsFlushing]) {
      this[kContext].once('flushHistory', this[kOnExit].bind(this));
      return;
    }
    this[kContext].off('line', this[kOnLine].bind(this));

    await this[kCloseHandle]();
  }

  async [kCloseHandle](): Promise<void> {
    if (this[kHistoryHandle] !== null) {
      const handle = this[kHistoryHandle];
      this[kHistoryHandle] = null;
      try {
        await handle.close();
      } catch (err) {
        debug('Error closing history file:', err);
      }
    }
  }

  /**
   * Closes the history file handle.
   * @returns {Promise<void>}
   */
  closeHandle(): Promise<void> {
    return this[kCloseHandle]();
  }

  [kReplHistoryMessage](): unknown {
    if (this[kHistory].length === 0) {
      ReplHistory[kWriteToOutput](
        this[kContext],
        '\nPersistent history support disabled. ' +
        'Set the NODE_REPL_HISTORY environment\nvariable to ' +
        'a valid, user-writable path to enable.\n',
      );
    }
    // First restore the original method on the context
    this[kContext]._historyPrev = this.historyPrev;
    // Then call it with the correct context
    return this[kContext]._historyPrev!();
  }
}

export {
  ReplHistory,
};
