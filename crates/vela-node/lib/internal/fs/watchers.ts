// Ported from Node.js v26.12.1, lib/internal/fs/watchers.js (MIT: see crates/vela-node/LICENSE).

import EventEmitter from 'node:events';
import { statSync } from 'node:fs';
import pathModule from 'node:path';
import { setInterval, clearInterval } from 'node:timers';
import { AbortError, UVException, codes } from 'node:internal/errors';
import { addAbortListener } from 'node:internal/events/abort_listener';
import {
  type StatsInstance as Stats,
  type BigIntStatsInstance as BigIntStats,
  getStatsFromBinding,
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
import { KeepAlive } from 'node:internal/vela/keepalive';
import { start as hostWatch, next as hostNext, stop as hostStop } from 'vela:node/fs_watch';

/** libuv's ENOENT. */
const UV_ENOENT = -2;

const {
  Date,
  Map,
  Promise,
  Symbol,
} = primordials;

export const kFSWatchStart: unique symbol = Symbol('kFSWatchStart') as typeof kFSWatchStart;
export const kFSStatWatcherStart = Symbol('kFSStatWatcherStart');
export const kFSStatWatcherAddOrCleanRef = Symbol('kFSStatWatcherAddOrCleanRef');

function makeZeroStats(bigint: boolean): Stats | BigIntStats {
  // The binding supplies ten metadata fields and four (seconds, nanoseconds)
  // pairs. Use the normal decoder, including for an absent file.
  return getStatsFromBinding(bigint ? new BigInt64Array(18) : new Float64Array(18));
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
  #id = 0;
  #closed = false;
  #keep = new KeepAlive();
  #abortListener: Disposable | undefined;

  [kFSWatchStart](
    filename: string,
    persistent = true,
    recursive = false,
    encoding = 'utf8',
    ignore?: IgnoreMatcher | IgnoreMatcher[],
    throwIfNoEntry = true,
  ): void {
    if (this.#id !== 0 || this.#closed) return;
    const ignoreFn = buildIgnoreMatcher(ignore);
    const resolved = pathModule.resolve(String(filename));
    const { 0: errno, 1: id } = hostWatch(resolved, Boolean(recursive));
    if (errno !== 0) {
      if (errno === UV_ENOENT && throwIfNoEntry === false) return;
      throw new UVException({ errno, syscall: 'watch', path: String(filename) });
    }
    this.#id = id;
    if (!persistent) this.#keep.unref();
    this.#pump(id, encoding, ignoreFn);
  }

  /** Waits for the kernel's events, one batch after another, until the watch closes. */
  #pump(id: number, encoding: string, ignoreFn: ((name: string) => boolean) | null): void {
    this.#keep.track(hostNext(id)).then(
      (events) => {
        if (this.#closed) return;
        try {
          for (let i = 0; i < events.length; i++) {
            if (this.#closed) break;
            const event = events[i];
            const name = event.slice(1);
            if (ignoreFn !== null && ignoreFn(name)) continue;
            this.emit('change', event[0] === 'r' ? 'rename' : 'change', encoding === 'buffer' ? Buffer.from(name) : name);
          }
        } catch (err) {
          process.nextTick(() => {
            throw err;
          });
        }
        if (events.length !== 0) this.#pump(id, encoding, ignoreFn);
      },
      (err: unknown) => {
        if (!this.#closed) this.emit('error', err);
      },
    );
  }

  close(): void {
    if (this.#closed) return;
    this.#closed = true;
    this.#abortListener?.[primordials.SymbolDispose]();
    this.#abortListener = undefined;
    if (this.#id !== 0) {
      hostStop(this.#id);
      this.#id = 0;
    }
    this.emit('close');
  }

  ref(): this {
    this.#keep.ref();
    return this;
  }

  unref(): this {
    this.#keep.unref();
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
    abortCleanup?.[primordials.SymbolDispose]();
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
