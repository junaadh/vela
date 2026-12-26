// Ported from Node.js v26.12.1, lib/internal/fs/recursive_watch.js (MIT: see crates/vela-node/LICENSE).

import EventEmitter from 'node:events';
import {
  basename as pathBasename,
  join as pathJoin,
  relative as pathRelative,
  resolve as pathResolve,
  sep as pathSep,
} from 'node:path';
import assert from 'node:internal/assert';
import type { AbortSignal } from 'node:internal/abort_controller';
import { AbortError, codes } from 'node:internal/errors';
import { getValidatedPath, type Dirent, type PathLike } from 'node:internal/fs/utils';
import { createIgnoreMatcher, kFSWatchStart, type IgnoreOption } from 'node:internal/fs/watchers';
import { kEmptyObject } from 'node:internal/util';
import { validateBoolean, validateAbortSignal, validateIgnoreOption } from 'node:internal/validators';

const {
  Promise,
  SafeMap,
  SafeSet,
  StringPrototypeStartsWith,
  SymbolAsyncIterator,
  String,
} = primordials;

const {
  ERR_INVALID_ARG_VALUE,
} = codes;

/** What this asks of node:fs. */
interface FsModule {
  watch(file: string, options: { persistent?: boolean }, onChange: (eventType: string, filename: string | null) => void): Watch;
  readdirSync(path: string, options: { withFileTypes: true }): Dirent[];
  statSync(path: string): Kind;
  statSync(path: string, options: { throwIfNoEntry: false }): Kind | undefined;
  lstatSync(path: string, options: { throwIfNoEntry: false }): Kind | undefined;
}

interface Watch {
  close(): void;
  ref(): void;
  unref(): void;
}

interface Kind {
  isDirectory(): boolean;
  isSymbolicLink(): boolean;
}

interface Options {
  persistent?: boolean | null;
  recursive?: boolean | null;
  signal?: AbortSignal | null;
  encoding?: string | null;
  ignore?: IgnoreOption;
  throwIfNoEntry?: boolean | null;
}

interface WatchError extends Error {
  code?: string;
  filename?: string;
}

interface IteratorResultLike {
  done?: boolean;
  value?: { eventType: string; filename: string };
}

let internalSync: FsModule | undefined;

// Asked for when used: a program may have put its own functions on node:fs.
function lazyLoadFsSync(): FsModule {
  if (internalSync === undefined) {
    const loaded: object = (require('node:fs') as typeof import('node:fs')).default;
    internalSync = loaded as FsModule;
  }
  return internalSync;
}

let kResistStopPropagation: symbol | undefined;

const kIsAIX = process.platform === 'aix';

function isPathMissingForWatch(error: WatchError, file: string): boolean {
  if (error.code === 'ENOENT') {
    return true;
  }
  // AIX reports ENODEV when the path disappears before fs.watch() starts.
  // Check that it is actually gone so other ENODEV errors still propagate.
  if (!kIsAIX || error.code !== 'ENODEV') {
    return false;
  }
  try {
    return lazyLoadFsSync().statSync(file, { throwIfNoEntry: false }) === undefined;
  } catch {
    return false;
  }
}

class FSWatcher extends EventEmitter {
  #options: Options;
  #closed = false;
  // Every path below the root that has been reported (or existed at start).
  #entries = new SafeSet<string>();
  // One fs.watch() per directory and symbolic link (and per file where the
  // directory watch does not report its entries).
  #watchers = new SafeMap<string, Watch>();
  #symbolicLinks = new SafeSet<string>();
  #rootPath = pathResolve();
  #ignoreMatcher: ((filename: string) => boolean) | null;

  constructor(options: Options = kEmptyObject as Options) {
    super();

    assert(typeof options === 'object');

    const { persistent, recursive, signal, encoding, ignore } = options;
    let { throwIfNoEntry } = options;

    // TODO(anonrig): Add non-recursive support to non-native-watcher for IBMi & AIX support.
    if (recursive != null) {
      validateBoolean(recursive, 'options.recursive');
    }

    if (persistent != null) {
      validateBoolean(persistent, 'options.persistent');
    }

    if (signal != null) {
      validateAbortSignal(signal, 'options.signal');
    }

    if (throwIfNoEntry != null) {
      validateBoolean(throwIfNoEntry, 'options.throwIfNoEntry');
    } else {
      throwIfNoEntry = true;
    }

    if (encoding != null) {
      // This is required since on macOS and Windows it throws ERR_INVALID_ARG_VALUE
      if (typeof encoding !== 'string') {
        throw new ERR_INVALID_ARG_VALUE('options.encoding', encoding);
      }
    }

    validateIgnoreOption(ignore, 'options.ignore');
    this.#ignoreMatcher = createIgnoreMatcher(ignore);

    this.#options = { persistent, recursive, signal, encoding, throwIfNoEntry };
  }

  close(): void {
    if (this.#closed) {
      return;
    }

    this.#closed = true;

    for (const watcher of this.#watchers.values()) {
      watcher.close();
    }
    this.#watchers.clear();
    this.#entries.clear();
    this.#symbolicLinks.clear();
    this.emit('close');
  }

  #emit(eventType: string, file: string): void {
    this.emit('change', eventType, pathRelative(this.#rootPath, file));
  }

  #forget(file: string): void {
    const watcher = this.#watchers.get(file);
    if (watcher !== undefined) {
      watcher.close();
      this.#watchers.delete(file);
    }
    this.#entries.delete(file);
    this.#symbolicLinks.delete(file);

    const childPrefix = file + pathSep;
    for (const entry of this.#entries) {
      if (StringPrototypeStartsWith(entry, childPrefix)) {
        this.#entries.delete(entry);
        this.#symbolicLinks.delete(entry);
        const childWatcher = this.#watchers.get(entry);
        if (childWatcher !== undefined) {
          childWatcher.close();
          this.#watchers.delete(entry);
        }
      }
    }
  }

  // Report an entry that vanished between being listed and being watched so
  // the caller can discard its stale bookkeeping.
  #watch(file: string, onChange: (eventType: string, filename: string | null) => void): boolean {
    if (this.#closed) {
      return false;
    }
    if (this.#watchers.has(file)) {
      return true;
    }
    const { watch } = lazyLoadFsSync();
    let watcher: Watch;
    try {
      watcher = watch(file, { persistent: this.#options.persistent as boolean }, onChange);
    } catch (err) {
      if (isPathMissingForWatch(err as WatchError, file) &&
          (file !== this.#rootPath || !this.#options.throwIfNoEntry)) {
        return false;
      }
      throw err;
    }
    this.#watchers.set(file, watcher);
    return true;
  }

  // Arms one watcher for `folder`, then registers entries that are not known
  // yet (emitting 'rename' for them unless this is the initial scan);
  // #addEntry() descends into subdirectories.
  #scanFolder(folder: string, initial: boolean): void {
    if (!this.#watch(folder, (eventType, filename) => this.#onFolderEvent(folder, filename))) {
      this.#forget(folder);
      return;
    }

    const { readdirSync } = lazyLoadFsSync();
    let entries: Dirent[];
    try {
      entries = readdirSync(folder, { withFileTypes: true });
    } catch (e) {
      const error = e as WatchError;
      if (error.code === 'ENOENT' || error.code === 'ENOTDIR') {
        if (folder === this.#rootPath && initial &&
            (error.code !== 'ENOENT' || this.#options.throwIfNoEntry)) {
          throw error;
        }
        if (!initial && !this.#closed) {
          this.#emit('rename', folder);
        }
        this.#forget(folder);
      } else {
        this.emit('error', error);
      }
      return;
    }

    for (let i = 0; i < entries.length; i++) {
      const entry = entries[i];
      if (this.#closed) {
        break;
      }
      const file = pathJoin(folder, entry.name as string);
      if (!this.#entries.has(file) && !this.#ignoreMatcher?.(pathRelative(this.#rootPath, file))) {
        this.#addEntry(file, entry, initial);
      }
    }
  }

  // `entry` is the Dirent or the lstat() Stats of `file`.
  #addEntry(file: string, entry: Kind, initial: boolean): void {
    this.#entries.add(file);
    if (!initial) {
      this.#emit('rename', file);
    }
    if (entry.isSymbolicLink()) {
      // The link target is watched so that changes behind the link surface
      // as a 'rename' of the link, as they always have on this code path.
      this.#symbolicLinks.add(file);
      if (!this.#watch(file, () => this.#emit('rename', file))) {
        this.#forget(file);
      }
    } else if (entry.isDirectory()) {
      this.#scanFolder(file, initial);
    } else if (process.platform !== 'linux') {
      // Inotify reports changes to a directory's entries, with their names, on the
      // directory's own watch, so one watcher per directory is enough on Linux.
      // kqueue and event ports only report that the directory itself changed, so
      // elsewhere every file keeps a watcher of its own as well.
      if (!this.#watch(file, () => this.#onEntryEvent(file))) {
        this.#forget(file);
      }
    }
  }

  #onFolderEvent(folder: string, filename: string | null): void {
    if (this.#closed) {
      return;
    }
    const { lstatSync, statSync } = lazyLoadFsSync();
    if (process.platform !== 'linux' || filename == null) {
      // All that is known is that something about `folder` changed.
      if (statSync(folder, { throwIfNoEntry: false }) === undefined) {
        this.#emit('rename', folder);
        this.#forget(folder);
      } else {
        this.#scanFolder(folder, false);
      }
      return;
    }
    // Events about the watched directory itself are reported under its own
    // name; those take the "unknown entry" path and are resolved by the parent.
    const file = pathJoin(folder, filename);

    if (!this.#entries.has(file)) {
      if (this.#ignoreMatcher?.(pathRelative(this.#rootPath, file))) {
        return;
      }
      const entry = lstatSync(file, { throwIfNoEntry: false });
      if (entry !== undefined) {
        this.#addEntry(file, entry, false);
      } else if (folder === this.#rootPath && statSync(folder, { throwIfNoEntry: false }) === undefined) {
        this.#emit('rename', folder);
        this.#forget(folder);
      }
      return;
    }

    this.#onEntryEvent(file);
  }

  // Something happened to a known entry: work out what from its current state.
  #onEntryEvent(file: string): void {
    if (this.#closed) {
      return;
    }
    const { statSync } = lazyLoadFsSync();
    const stats = statSync(file, { throwIfNoEntry: false });
    if (stats === undefined) {
      this.#emit('rename', file);
      this.#forget(file);
    } else if (this.#symbolicLinks.has(file)) {
      this.#emit('rename', file);
    } else if (stats.isDirectory()) {
      this.#scanFolder(file, false);
    } else {
      this.#emit('change', file);
    }
  }

  #watchRootFile(file: string): void {
    const { statSync } = lazyLoadFsSync();
    this.#entries.add(file);
    if (!this.#watch(file, () => {
      if (this.#closed) {
        return;
      }
      if (statSync(file, { throwIfNoEntry: false }) === undefined) {
        this.#emit('rename', file);
        this.#forget(file);
      } else {
        this.emit('change', 'change', pathBasename(file));
      }
    })) {
      this.#forget(file);
    }
  }

  [kFSWatchStart](filename: PathLike): void {
    const path = pathResolve(String(getValidatedPath(filename)));

    try {
      const file = lazyLoadFsSync().statSync(path);

      this.#rootPath = path;
      this.#closed = false;

      if (file.isDirectory()) {
        this.#scanFolder(path, true);
      } else {
        this.#watchRootFile(path);
      }
    } catch (e) {
      const error = e as WatchError;
      if (this.#options.throwIfNoEntry || error.code !== 'ENOENT') {
        error.filename = path;
        this.close();
        throw error;
      }
    }
  }

  ref(): void {
    for (const watcher of this.#watchers.values()) {
      watcher.ref();
    }
  }

  unref(): void {
    for (const watcher of this.#watchers.values()) {
      watcher.unref();
    }
  }

  [SymbolAsyncIterator]() {
    const signal = this.#options.signal;
    const promiseExecutor = signal == null ?
      (resolve: (result: IteratorResultLike) => void) => {
        this.once('change', (eventType: string, filename: string) => {
          resolve({ __proto__: null, value: { eventType, filename } } as IteratorResultLike);
        });
      } : (resolve: (result: IteratorResultLike) => void, reject: (reason: unknown) => void) => {
        const onAbort = () => {
          this.close();
          reject(new AbortError(undefined, { cause: signal.reason }));
        };
        if (signal.aborted) return onAbort();
        kResistStopPropagation ??= (require('node:internal/event_target') as { kResistStopPropagation: symbol }).kResistStopPropagation;
        signal.addEventListener('abort', onAbort, { __proto__: null, once: true, [kResistStopPropagation as symbol]: true });
        this.once('change', (eventType: string, filename: string) => {
          signal.removeEventListener('abort', onAbort);
          resolve({ __proto__: null, value: { eventType, filename } } as IteratorResultLike);
        });
      };
    return {
      next: () => (this.#closed ?
        { __proto__: null, done: true } :
        new Promise<IteratorResultLike>(promiseExecutor)),
      return: () => {
        this.close();
        return { __proto__: null, done: true };
      },
      [SymbolAsyncIterator]() { return this; },
    };
  }
}

const mod = {
  FSWatcher,
  kFSWatchStart,
};
export { FSWatcher };
export default mod;
export { mod as 'module.exports' };
