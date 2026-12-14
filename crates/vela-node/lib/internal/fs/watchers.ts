// Ported from Node.js v26.12.1, lib/internal/fs/watchers.js (MIT: see crates/vela-node/LICENSE).

import EventEmitter from 'node:events';
import { statSync, readdirSync } from 'node:fs';
import pathModule from 'node:path';
import { setInterval, clearInterval } from 'node:timers';
import { AbortError, codes } from 'node:internal/errors';
import { addAbortListener } from 'node:internal/events/abort_listener';
import {
  Stats,
  BigIntStats,
  getValidatedPath,
  type PathLike,
} from 'node:internal/fs/utils';
import { match as matchGlob } from 'node:internal/fs/glob';
import {
  validateAbortSignal,
  validateBoolean,
  validateUint32,
} from 'node:internal/validators';
import type { AbortSignal } from 'node:internal/abort_controller';

const {
  Date,
  Map,
  Promise,
  Symbol,
  SymbolDispose,
} = primordials;

export const kFSWatchStart = Symbol('kFSWatchStart');
export const kFSStatWatcherStart = Symbol('kFSStatWatcherStart');
export const kFSStatWatcherAddOrCleanRef = Symbol('kFSStatWatcherAddOrCleanRef');

function makeZeroStats(bigint: boolean): Stats | BigIntStats {
  if (bigint) {
    return new BigIntStats(
      0n, 0n, 0n, 0n, 0n, 0n, 0n, 0n, 0n, 0n, 0n, 0n, 0n, 0n, 0n,
    );
  }
  return new Stats(0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0);
}

function safeStat(filename: string, bigint: boolean): Stats | BigIntStats {
  try {
    return statSync(filename, { bigint }) as Stats | BigIntStats;
  } catch {
    return makeZeroStats(bigint);
  }
}

function statsChanged(prev: Stats | BigIntStats, curr: Stats | BigIntStats): boolean {
  return (
    prev.mtimeMs !== curr.mtimeMs ||
    prev.ctimeMs !== curr.ctimeMs ||
    prev.size !== curr.size ||
    prev.ino !== curr.ino ||
    prev.mode !== curr.mode ||
    prev.nlink !== curr.nlink
  );
}

export class StatWatcher extends EventEmitter {
  #bigint: boolean;
  #timer: ReturnType<typeof setInterval> | null = null;
  #refCount = 0;
  #persistent = true;
  #prev: Stats | BigIntStats | null = null;
  #filename = '';

  constructor(bigint = false) {
    super();
    this.#bigint = Boolean(bigint);
  }

  [kFSStatWatcherStart](filename: string, persistent: boolean, interval: number): void {
    if (this.#timer !== null) return;
    validateBoolean(persistent, 'persistent');
    validateUint32(interval, 'interval');
    this.#filename = filename;
    this.#persistent = persistent;
    this.#refCount = 1;
    this.#prev = safeStat(filename, this.#bigint);

    const pollMs = interval === 0 ? 5007 : interval;
    this.#timer = setInterval(() => {
      const curr = safeStat(this.#filename, this.#bigint);
      const prev = this.#prev!;
      if (statsChanged(prev, curr)) {
        this.#prev = curr;
        this.emit('change', curr, prev);
      }
    }, pollMs);

    if (!persistent && typeof this.#timer.unref === 'function') {
      this.#timer.unref();
    }
  }

  [kFSStatWatcherAddOrCleanRef](action: 'add' | 'clean' | 'cleanAll'): void {
    if (action === 'add') {
      this.#refCount++;
    } else if (action === 'clean') {
      this.#refCount = Math.max(0, this.#refCount - 1);
    } else if (action === 'cleanAll') {
      this.#refCount = 0;
    }
  }

  stop(): void {
    if (this.#timer !== null) {
      clearInterval(this.#timer);
      this.#timer = null;
      this.emit('stop');
    }
  }

  ref(): this {
    if (this.#timer && typeof this.#timer.ref === 'function') {
      this.#timer.ref();
    }
    return this;
  }

  unref(): this {
    if (this.#timer && typeof this.#timer.unref === 'function') {
      this.#timer.unref();
    }
    return this;
  }
}

interface SnapshotEntry {
  mtimeMs: number;
  size: number;
  ino: number;
  isDir: boolean;
}

function takeSnapshot(root: string, recursive: boolean): Map<string, SnapshotEntry> {
  const map = new Map<string, SnapshotEntry>();
  try {
    const st = statSync(root);
    if (!st.isDirectory()) {
      map.set(pathModule.basename(root), {
        mtimeMs: st.mtimeMs,
        size: st.size,
        ino: st.ino,
        isDir: false,
      });
      return map;
    }
  } catch {
    return map;
  }

  const walk = (dir: string, prefix: string): void => {
    let entries: string[];
    try {
      entries = readdirSync(dir) as string[];
    } catch {
      return;
    }
    for (let i = 0; i < entries.length; i++) {
      const name = entries[i];
      const full = pathModule.join(dir, name);
      const rel = prefix ? `${prefix}/${name}` : name;
      try {
        const st = statSync(full);
        const isDir = st.isDirectory();
        map.set(rel, {
          mtimeMs: st.mtimeMs,
          size: st.size,
          ino: st.ino,
          isDir,
        });
        if (recursive && isDir) {
          walk(full, rel);
        }
      } catch {
        // ignore vanished entries
      }
    }
  };
  walk(root, '');
  return map;
}

type IgnoreMatcher = string | RegExp | ((filename: string) => boolean);

function buildIgnoreMatcher(ignore: unknown): ((name: string) => boolean) | null {
  if (ignore === undefined || ignore === null) return null;
  const items: unknown[] = Array.isArray(ignore) ? ignore : [ignore];
  const matchers: Array<(name: string) => boolean> = [];
  for (let i = 0; i < items.length; i++) {
    const item = items[i];
    if (typeof item === 'function') {
      matchers.push(item as (name: string) => boolean);
    } else if (item instanceof RegExp) {
      matchers.push((name: string) => item.test(name));
    } else if (typeof item === 'string') {
      matchers.push((name: string) => matchGlob(name, item, false));
    } else {
      throw new codes.ERR_INVALID_ARG_TYPE(
        'options.ignore',
        ['string', 'RegExp', 'Function', 'Array'],
        item,
      );
    }
  }
  return (name: string): boolean => {
    for (let i = 0; i < matchers.length; i++) {
      if (matchers[i](name)) return true;
    }
    return false;
  };
}

export class FSWatcher extends EventEmitter {
  #timer: ReturnType<typeof setInterval> | null = null;
  #closed = false;
  #abortListener: Disposable | undefined;

  [kFSWatchStart](
    filename: string,
    persistent = true,
    recursive = false,
    encoding = 'utf8',
    ignore?: IgnoreMatcher | IgnoreMatcher[],
    throwIfNoEntry = true,
  ): void {
    const ignoreFn = buildIgnoreMatcher(ignore);
    const resolved = pathModule.resolve(String(filename));
    // Verify target exists when throwIfNoEntry is true
    try {
      statSync(resolved);
    } catch (err) {
      if (throwIfNoEntry !== false) {
        throw err;
      }
    }

    let prev = takeSnapshot(resolved, Boolean(recursive));
    this.#timer = setInterval(() => {
      if (this.#closed) return;
      const curr = takeSnapshot(resolved, Boolean(recursive));
      curr.forEach((entry, key) => {
        if (ignoreFn && ignoreFn(key)) return;
        const old = prev.get(key);
        const outName = encoding === 'buffer' ? Buffer.from(key) : key;
        if (!old) {
          this.emit('change', 'rename', outName);
        } else if (old.mtimeMs !== entry.mtimeMs || old.size !== entry.size || old.ino !== entry.ino) {
          this.emit('change', 'change', outName);
        }
      });
      prev.forEach((_entry, key) => {
        if (ignoreFn && ignoreFn(key)) return;
        if (!curr.has(key)) {
          const outName = encoding === 'buffer' ? Buffer.from(key) : key;
          this.emit('change', 'rename', outName);
        }
      });
      prev = curr;
    }, 50);

    if (!persistent && typeof this.#timer.unref === 'function') {
      this.#timer.unref();
    }
  }

  close(): void {
    if (this.#closed) return;
    this.#closed = true;
    this.#abortListener?.[SymbolDispose]();
    this.#abortListener = undefined;
    if (this.#timer !== null) {
      clearInterval(this.#timer);
      this.#timer = null;
    }
    this.emit('close');
  }

  ref(): this {
    if (this.#timer && typeof this.#timer.ref === 'function') {
      this.#timer.ref();
    }
    return this;
  }

  unref(): this {
    if (this.#timer && typeof this.#timer.unref === 'function') {
      this.#timer.unref();
    }
    return this;
  }
}

export async function* watch(
  filename: PathLike,
  options: {
    persistent?: boolean;
    recursive?: boolean;
    encoding?: string;
    ignore?: IgnoreMatcher | IgnoreMatcher[];
    throwIfNoEntry?: boolean;
    signal?: AbortSignal;
  } = {},
): AsyncGenerator<{ eventType: string; filename: string | Buffer }> {
  const path = String(getValidatedPath(filename));
  const { signal } = options;
  if (signal !== undefined) {
    validateAbortSignal(signal, 'options.signal');
    if (signal.aborted) {
      throw new AbortError(undefined, { cause: signal.reason });
    }
  }
  const watcher = new FSWatcher();
  const queue: Array<{ eventType: string; filename: string | Buffer }> = [];
  let resolveNext: (() => void) | null = null;
  let error: unknown = null;
  let done = false;
  let abortCleanup: Disposable | undefined;

  if (signal !== undefined) {
    abortCleanup = addAbortListener(signal, () => {
      error = new AbortError(undefined, { cause: signal.reason });
      done = true;
      watcher.close();
      if (resolveNext) {
        const r = resolveNext;
        resolveNext = null;
        r();
      }
    });
  }

  watcher.on('change', (eventType: string, name: string | Buffer) => {
    queue.push({ eventType, filename: name });
    if (resolveNext) {
      const r = resolveNext;
      resolveNext = null;
      r();
    }
  });
  watcher.on('error', (err: unknown) => {
    error = err;
    done = true;
    if (resolveNext) {
      const r = resolveNext;
      resolveNext = null;
      r();
    }
  });
  watcher.on('close', () => {
    done = true;
    if (resolveNext) {
      const r = resolveNext;
      resolveNext = null;
      r();
    }
  });

  watcher[kFSWatchStart](
    path,
    options.persistent ?? true,
    options.recursive ?? false,
    options.encoding ?? 'utf8',
    options.ignore,
    options.throwIfNoEntry ?? true,
  );

  try {
    while (true) {
      if (queue.length > 0) {
        yield queue.shift()!;
        continue;
      }
      if (error !== null) {
        throw error;
      }
      if (done) {
        return;
      }
      await new Promise<void>((resolve) => {
        resolveNext = resolve;
      });
    }
  } finally {
    abortCleanup?.[SymbolDispose]();
    watcher.close();
  }
}

export default {
  kFSWatchStart,
  kFSStatWatcherStart,
  kFSStatWatcherAddOrCleanRef,
  FSWatcher,
  StatWatcher,
  watch,
};
