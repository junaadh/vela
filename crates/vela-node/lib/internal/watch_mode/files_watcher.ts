// Ported from Node.js v26.12.1, lib/internal/watch_mode/files_watcher.js
// (MIT: see crates/vela-node/LICENSE).

import type { ChildProcess } from 'node:child_process';
import EventEmitter from 'node:events';
import { watch } from 'node:fs';
import { dirname, resolve, sep } from 'node:path';
import { clearTimeout, setTimeout } from 'node:timers';
import type { AbortSignal } from 'node:internal/abort_controller';
import { addAbortListener } from 'node:internal/events/abort_listener';
import { TIMEOUT_MAX } from 'node:internal/timers';
import { fileURLToPath } from 'node:internal/url';
import { kEmptyObject } from 'node:internal/util';
import { validateNumber, validateOneOf } from 'node:internal/validators';

const {
  ArrayIsArray,
  ArrayPrototypeForEach,
  Boolean,
  SafeMap,
  SafeSet,
  SafeWeakMap,
  StringPrototypeEndsWith,
  StringPrototypeStartsWith,
} = primordials;

const supportsRecursiveWatching = process.platform === 'win32' ||
  process.platform === 'darwin';

const supportsDirectoryWatching = supportsRecursiveWatching ||
  process.platform === 'linux';

const isParentPath = (parentCandidate: string, childCandidate: string): boolean => {
  const parent = resolve(parentCandidate);
  const child = resolve(childCandidate);
  const normalizedParent = StringPrototypeEndsWith(parent, sep) ? parent : parent + sep;
  return StringPrototypeStartsWith(child, normalizedParent);
};

export interface FilesWatcherOptions {
  debounce?: number;
  mode?: 'filter' | 'all';
  signal?: AbortSignal;
}

/** What a `changed` event tells: which owners depend on what changed. */
export interface FilesChange {
  owners: Set<PropertyKey>;
  eventType: string;
  trigger: string | undefined;
}

interface PathOptions {
  allowMissing?: boolean;
  watchEntries?: boolean;
}

interface PathWatcher {
  handle: ReturnType<typeof watch>;
  recursive: boolean;
}

interface IPCHandlers {
  parentToChild: (message: unknown) => void;
  childToParent: (message: unknown) => void;
}

class FilesWatcher extends EventEmitter {
  #watchers: Map<string, PathWatcher> = new SafeMap();
  #filteredFiles: Set<PropertyKey> = new SafeSet();
  #dependencyOwners: Map<PropertyKey, Set<PropertyKey>> = new SafeMap();
  #ownerDependencies: Map<PropertyKey, Set<string>> = new SafeMap();
  #debounceOwners: Set<PropertyKey> = new SafeSet();
  #debounceTimer: ReturnType<typeof setTimeout> | null | undefined;
  #debounceTrigger: string | undefined;
  #debounce: number;
  #mode: 'filter' | 'all';
  #signal: AbortSignal | undefined;
  #passthroughIPC = false;
  #ipcHandlers: WeakMap<ChildProcess, IPCHandlers> = new SafeWeakMap();

  constructor({ debounce = 200, mode = 'filter', signal }: FilesWatcherOptions = kEmptyObject) {
    super({ captureRejections: true });

    validateNumber(debounce, 'options.debounce', 0, TIMEOUT_MAX);
    validateOneOf(mode, 'options.mode', ['filter', 'all']);
    this.#debounce = debounce;
    this.#mode = mode;
    this.#signal = signal;
    this.#passthroughIPC = Boolean(process.send);

    if (signal) {
      addAbortListener(signal, () => this.clear());
    }
  }

  #isPathWatched(path: string): boolean {
    if (this.#watchers.has(path)) {
      return true;
    }

    for (const { 0: watchedPath, 1: watcher } of this.#watchers.entries()) {
      if (watcher.recursive && isParentPath(watchedPath, path)) {
        return true;
      }
    }

    return false;
  }

  #removeWatchedChildren(path: string): void {
    for (const { 0: watchedPath, 1: watcher } of this.#watchers.entries()) {
      if (path !== watchedPath && isParentPath(path, watchedPath)) {
        this.#unwatch(watcher);
        this.#watchers.delete(watchedPath);
      }
    }
  }

  #unwatch(watcher: PathWatcher): void {
    watcher.handle.removeAllListeners();
    watcher.handle.close();
  }

  #onChange(trigger: string, eventType: string): void {
    if (this.#mode === 'filter' && !this.#filteredFiles.has(trigger)) {
      return;
    }
    const owners = this.#dependencyOwners.get(trigger);
    if (owners) {
      for (const owner of owners) {
        this.#debounceOwners.add(owner);
      }
    }
    this.#debounceTrigger = trigger;
    clearTimeout(this.#debounceTimer);
    this.#debounceTimer = setTimeout(() => {
      this.#debounceTimer = null;
      this.emit('changed', { owners: this.#debounceOwners, eventType, trigger: this.#debounceTrigger });
      this.#debounceOwners.clear();
      this.#debounceTrigger = undefined;
    }, this.#debounce).unref();
  }

  get watchedPaths(): string[] {
    return [...this.#watchers.keys()];
  }

  watchPath(path: string, recursive = true, options: PathOptions = kEmptyObject): void {
    if (this.#isPathWatched(path)) {
      return;
    }
    // `watchEntries` tells that `path` is a directory whose entries are
    // reported by name, as opposed to a single watched file.
    const { allowMissing = false, watchEntries = recursive } = options;

    const watcher = watch(path, { recursive, signal: this.#signal, throwIfNoEntry: !allowMissing });
    watcher.on('change', (eventType: string, fileName: string | null) => {
      // `fileName` can be `null` if it cannot be determined. See
      // https://github.com/nodejs/node/pull/49891#issuecomment-1744673430.
      this.#onChange(watchEntries ? resolve(path, fileName ?? '') : path, eventType);
    });
    this.#watchers.set(path, { handle: watcher, recursive });
    if (recursive) {
      this.#removeWatchedChildren(path);
    }
  }

  filterFile(file: string, owner?: PropertyKey | null, options: PathOptions = kEmptyObject): void {
    if (!file) return;
    if (supportsRecursiveWatching) {
      this.watchPath(dirname(file), true, options);
    } else if (supportsDirectoryWatching) {
      // Watch the parent directory non-recursively rather than the file
      // itself. A watch bound to the file's inode stops receiving events once
      // the file is replaced via unlink+create or rename (atomic saves, Docker
      // Compose watch, ...), so only the first replacement would be detected.
      // Watching the directory keeps working across replacements, and unrelated
      // siblings are discarded by the `filter` mode check in `#onChange`.
      this.watchPath(dirname(file), false, { ...options, watchEntries: true });
    } else {
      this.watchPath(file, false, options);
    }
    this.#filteredFiles.add(file);
    if (owner) {
      const owners = this.#dependencyOwners.get(file) ?? new SafeSet<PropertyKey>();
      const dependencies = this.#ownerDependencies.get(file) ?? new SafeSet<string>();
      owners.add(owner);
      dependencies.add(file);
      this.#dependencyOwners.set(file, owners);
      this.#ownerDependencies.set(owner, dependencies);
    }
  }

  #setupIPC(child: ChildProcess): void {
    const handlers: IPCHandlers = {
      parentToChild: (message) => { child.send!(message); },
      childToParent: (message) => { process.send!(message); },
    };
    this.#ipcHandlers.set(child, handlers);
    process.on('message', handlers.parentToChild);
    child.on('message', handlers.childToParent);
  }

  destroyIPC(child: ChildProcess): void {
    const handlers = this.#ipcHandlers.get(child);
    if (this.#passthroughIPC && handlers !== undefined) {
      process.off('message', handlers.parentToChild);
      child.off('message', handlers.childToParent);
    }
  }

  watchChildProcessModules(child: ChildProcess, key: PropertyKey | null = null): void {
    if (this.#passthroughIPC) {
      this.#setupIPC(child);
    }

    child.on('message', (message: Record<string, unknown>) => {
      try {
        const required = message['watch:require'];
        if (ArrayIsArray(required)) {
          ArrayPrototypeForEach(required, (file: string) => this.filterFile(file, key));
        }
        const imported = message['watch:import'];
        if (ArrayIsArray(imported)) {
          ArrayPrototypeForEach(imported, (file: string) => this.filterFile(fileURLToPath(file), key));
        }
      } catch {
        // Failed watching file. ignore
      }
    });
  }
  unfilterFilesOwnedBy(owners: Set<PropertyKey>): void {
    owners.forEach((owner) => {
      this.#ownerDependencies.get(owner)?.forEach((dependency) => {
        this.#filteredFiles.delete(dependency);
        this.#dependencyOwners.get(dependency)?.delete(owner);
        if (this.#dependencyOwners.get(dependency)?.size === 0) {
          this.#dependencyOwners.delete(dependency);
        }
      });
      this.#filteredFiles.delete(owner);
      this.#dependencyOwners.delete(owner);
      this.#ownerDependencies.delete(owner);
    });
  }
  clearFileFilters(): void {
    this.#filteredFiles.clear();
  }
  clear(): void {
    clearTimeout(this.#debounceTimer);
    this.#debounceTimer = null;
    this.#debounceOwners.clear();
    this.#debounceTrigger = undefined;
    this.#watchers.forEach(this.#unwatch);
    this.#watchers.clear();
    this.#filteredFiles.clear();
    this.#dependencyOwners.clear();
    this.#ownerDependencies.clear();
  }
}

export default { FilesWatcher };
export { FilesWatcher };
