// Ported from Node.js v26.12.1, lib/internal/fs/watchers.js (MIT: see crates/vela-node/LICENSE).

import { Buffer } from 'node:buffer';
import EventEmitter from 'node:events';
import { toNamespacedPath } from 'node:path';
import assert from 'node:internal/assert';
import type { MinimatchOptions } from 'node:internal/deps/minimatch/index';
import { AbortError, UVException, codes } from 'node:internal/errors';
import type { AbortSignal } from 'node:internal/abort_controller';
import { symbols } from 'node:internal/async_hooks';
import { getStatsFromBinding, getValidatedPath, type PathLike } from 'node:internal/fs/utils';
import { getLazy, isMacOS, isWindows, kEmptyObject, loadFor } from 'node:internal/util';
import { isRegExp } from 'node:internal/util/types';
import {
  validateAbortSignal,
  validateBoolean,
  validateIgnoreOption,
  validateInteger,
  validateObject,
  validateOneOf,
  validateUint32,
} from 'node:internal/validators';
import { FSEvent, StatWatcher as StatHandle } from 'vela:node/fs_event_wrap';

const {
  ArrayIsArray,
  ArrayPrototypePush,
  ArrayPrototypeShift,
  Error,
  ObjectDefineProperty,
  PromiseWithResolvers,
  RegExpPrototypeExec,
  Symbol,
  BigInt64Array,
  String,
} = primordials;

const {
  ERR_FS_WATCH_QUEUE_OVERFLOW,
  ERR_INVALID_ARG_VALUE,
} = codes;

const { owner_symbol } = symbols;
const { isEncoding } = Buffer;

const UV_ENOENT = -2;
const UV_ENOSPC = -28;

const kOldStatus: unique symbol = Symbol('kOldStatus') as typeof kOldStatus;
const kUseBigint: unique symbol = Symbol('kUseBigint') as typeof kUseBigint;

export const kFSWatchStart: unique symbol = Symbol('kFSWatchStart') as typeof kFSWatchStart;
export const kFSStatWatcherStart: unique symbol = Symbol('kFSStatWatcherStart') as typeof kFSStatWatcherStart;
const KFSStatWatcherRefCount: unique symbol = Symbol('KFSStatWatcherRefCount') as typeof KFSStatWatcherRefCount;
const KFSStatWatcherMaxRefCount: unique symbol = Symbol('KFSStatWatcherMaxRefCount') as typeof KFSStatWatcherMaxRefCount;
export const kFSStatWatcherAddOrCleanRef: unique symbol = Symbol('kFSStatWatcherAddOrCleanRef') as typeof kFSStatWatcherAddOrCleanRef;

type Matcher = (filename: string) => boolean;
export type IgnoreOption = string | RegExp | Matcher | Array<string | RegExp | Matcher>;

const lazyMinimatch = getLazy(loadFor(['watch'], () =>
  require('node:internal/deps/minimatch/index') as typeof import('node:internal/deps/minimatch/index')));

/**
 * Creates an ignore matcher function from the ignore option.
 * @returns A function that returns true if filename should be ignored
 */
function createIgnoreMatcher(ignore: IgnoreOption | null | undefined): Matcher | null {
  if (ignore == null) return null;
  const matchers = (ArrayIsArray(ignore) ? ignore : [ignore]) as Array<string | RegExp | Matcher>;
  const compiled: Matcher[] = [];

  for (let i = 0; i < matchers.length; i++) {
    const matcher = matchers[i];
    if (typeof matcher === 'string') {
      const mm = new (lazyMinimatch().Minimatch)(matcher, {
        __proto__: null,
        nocase: isWindows || isMacOS,
        windowsPathsNoEscape: true,
        nonegate: true,
        nocomment: true,
        optimizationLevel: 2,
        platform: process.platform,
        // matchBase allows patterns without slashes to match the basename
        // e.g., '*.log' matches 'subdir/file.log'
        matchBase: true,
      } as MinimatchOptions);
      ArrayPrototypePush(compiled, (filename: string) => mm.match(filename));
    } else if (isRegExp(matcher)) {
      ArrayPrototypePush(compiled, (filename: string) => RegExpPrototypeExec(matcher as RegExp, filename) !== null);
    } else {
      // Function
      ArrayPrototypePush(compiled, matcher as Matcher);
    }
  }

  return (filename) => {
    for (let i = 0; i < compiled.length; i++) {
      if (compiled[i](filename)) return true;
    }
    return false;
  };
}

/** A watch's failure, as Node throws and emits it. */
function watchError(errno: number, path: string | Buffer | null): Error {
  const error = new UVException({
    errno,
    syscall: 'watch',
    path: path === null ? undefined : String(path),
    message: errno === UV_ENOSPC ?
      'System limit for number of file watchers reached' : '',
  }) as Error & { filename?: string | Buffer | null };
  error.filename = path;
  return error;
}

function emitStop(self: { emit(event: string): boolean }): void {
  self.emit('stop');
}

class StatWatcher extends EventEmitter {
  _handle: (StatHandle & { [owner: symbol]: StatWatcher }) | null = null;
  [kOldStatus] = -1;
  [kUseBigint]: boolean;
  [KFSStatWatcherRefCount] = 1;
  [KFSStatWatcherMaxRefCount] = 1;

  constructor(bigint?: boolean) {
    super();
    this[kUseBigint] = bigint as boolean;
  }

  // This method is a noop if the watcher has already been started.
  [kFSStatWatcherStart](filename: PathLike, persistent: boolean, interval: number): void {
    if (this._handle !== null)
      return;

    this._handle = new StatHandle(this[kUseBigint]) as StatHandle & { [owner: symbol]: StatWatcher };
    this._handle[owner_symbol] = this;
    this._handle.onchange = (newStatus, stats) => {
      const offset = 18;
      if (this[kOldStatus] === -1 &&
          newStatus === -1 &&
          stats[2] === stats[16]) {
        return;
      }

      this[kOldStatus] = newStatus;
      if (stats instanceof BigInt64Array) {
        this.emit('change', getStatsFromBinding(stats), getStatsFromBinding(stats, offset));
      } else {
        this.emit('change', getStatsFromBinding(stats), getStatsFromBinding(stats, offset));
      }
    };
    if (!persistent)
      this.unref();

    // uv_fs_poll is a little more powerful than ev_stat but we curb it for
    // the sake of backwards compatibility.
    this[kOldStatus] = -1;

    const path = String(getValidatedPath(filename, 'filename'));
    validateUint32(interval, 'interval');
    // Coerce -0 to +0.
    interval += 0;
    const err = this._handle.start(toNamespacedPath(path), interval);
    if (err) {
      throw watchError(err, path);
    }
  }

  // To maximize backward-compatibility for the end user,
  // a no-op stub method has been added instead of
  // totally removing StatWatcher.prototype.start.
  // This should not be documented.
  start(): void {}

  // This method is a noop if the watcher has not been started.
  stop(): void {
    if (this._handle === null)
      return;

    process.nextTick(emitStop, this);
    this._handle.close();
    this._handle = null;
  }

  // Clean up or add ref counters.
  [kFSStatWatcherAddOrCleanRef](operate: 'add' | 'clean' | 'cleanAll'): void {
    if (operate === 'add') {
      // Add a Ref
      this[KFSStatWatcherRefCount]++;
      this[KFSStatWatcherMaxRefCount]++;
    } else if (operate === 'clean') {
      // Clean up a single
      this[KFSStatWatcherMaxRefCount]--;
      this.unref();
    } else if (operate === 'cleanAll') {
      // Clean up all
      this[KFSStatWatcherMaxRefCount] = 0;
      this[KFSStatWatcherRefCount] = 0;
      this._handle?.unref();
    }
  }

  ref(): this {
    // Avoid refCount calling ref multiple times causing unref to have no effect.
    if (this[KFSStatWatcherRefCount] === this[KFSStatWatcherMaxRefCount])
      return this;
    if (this._handle && this[KFSStatWatcherRefCount]++ === 0)
      this._handle.ref();
    return this;
  }

  unref(): this {
    // Avoid refCount calling unref multiple times causing ref to have no effect.
    if (this[KFSStatWatcherRefCount] === 0) return this;
    if (this._handle && --this[KFSStatWatcherRefCount] === 0)
      this._handle.unref();
    return this;
  }
}

type OwnedEvent = FSEvent & { [owner: symbol]: unknown };

class FSWatcher extends EventEmitter {
  _handle: OwnedEvent | null = new FSEvent() as OwnedEvent;
  _ignoreMatcher: Matcher | null = null;

  constructor() {
    super();
    const handle = this._handle as OwnedEvent;
    handle[owner_symbol] = this;
    handle.onchange = (status, eventType, filename) => {
      // TODO(joyeecheung): we may check self._handle.initialized here
      // and return if that is false. This allows us to avoid firing the event
      // after the handle is closed, and to fire both UV_RENAME and UV_CHANGE
      // if they are set by libuv at the same time.
      if (status < 0) {
        if (this._handle !== null) {
          // We don't use this.close() here to avoid firing the close event.
          this._handle.close();
          this._handle = null;  // Make the handle garbage collectable.
        }
        this.emit('error', watchError(status, filename));
      } else {
        // Filter events if ignore matcher is set and filename is available
        if (filename != null && this._ignoreMatcher?.(filename as string)) {
          return;
        }
        this.emit('change', eventType, filename);
      }
    };
  }

  // This method is a noop if the watcher has already been started.
  [kFSWatchStart](
    filename: PathLike,
    persistent?: boolean,
    recursive?: boolean,
    encoding?: string | null,
    ignore?: IgnoreOption,
    throwIfNoEntry = true,
  ): void {
    if (this._handle === null) {  // closed
      return;
    }
    assert(this._handle instanceof FSEvent, 'handle must be a FSEvent');
    if (this._handle.initialized) {  // already started
      return;
    }

    const path = String(getValidatedPath(filename, 'filename'));

    // Validate and create the ignore matcher
    validateIgnoreOption(ignore, 'options.ignore');
    this._ignoreMatcher = createIgnoreMatcher(ignore);

    const err = this._handle.start(toNamespacedPath(path),
                                   persistent as boolean,
                                   recursive as boolean,
                                   encoding);
    if (err) {
      if (!throwIfNoEntry && err === UV_ENOENT) {
        return;
      }

      throw watchError(err, path);
    }
  }

  // To maximize backward-compatibility for the end user,
  // a no-op stub method has been added instead of
  // totally removing FSWatcher.prototype.start.
  // This should not be documented.
  start(): void {}

  // This method is a noop if the watcher has not been started or
  // has already been closed.
  close(): void {
    if (this._handle === null) {  // closed
      return;
    }
    assert(this._handle instanceof FSEvent, 'handle must be a FSEvent');
    if (!this._handle.initialized) {  // not started
      return;
    }
    this._handle.close();
    this._handle = null;  // Make the handle garbage collectable.
    process.nextTick(emitCloseNT, this);
  }

  ref(): this {
    if (this._handle) this._handle.ref();
    return this;
  }

  unref(): this {
    if (this._handle) this._handle.unref();
    return this;
  }
}

function emitCloseNT(self: { emit(event: string): boolean }): void {
  self.emit('close');
}

// Legacy alias on the C++ wrapper object. This is not public API, so we may
// want to runtime-deprecate it at some point. There's no hurry, though.
ObjectDefineProperty(FSEvent.prototype, 'owner', {
  __proto__: null,
  get(this: OwnedEvent) { return this[owner_symbol]; },
  set(this: OwnedEvent, v: unknown) { this[owner_symbol] = v; },
});

interface WatchOptions {
  persistent?: boolean;
  recursive?: boolean;
  encoding?: string;
  maxQueue?: number;
  overflow?: string;
  signal?: AbortSignal;
  ignore?: IgnoreOption;
}

interface WatchEvent {
  eventType: string;
  filename: string | Buffer | null;
}

let kResistStopPropagation: symbol | undefined;

async function* watch(filename: PathLike, options: WatchOptions = kEmptyObject as WatchOptions): AsyncGenerator<WatchEvent> {
  const path = toNamespacedPath(String(getValidatedPath(filename)));
  validateObject(options, 'options');

  const {
    persistent = true,
    recursive = false,
    encoding = 'utf8',
    maxQueue = 2048,
    overflow = 'ignore',
    signal,
    ignore,
  } = options;

  validateBoolean(persistent, 'options.persistent');
  validateBoolean(recursive, 'options.recursive');
  validateInteger(maxQueue, 'options.maxQueue');
  validateOneOf(overflow, 'options.overflow', ['ignore', 'error']);
  validateAbortSignal(signal, 'options.signal');
  validateIgnoreOption(ignore, 'options.ignore');

  if (encoding && !isEncoding(encoding)) {
    const reason = 'is invalid encoding';
    throw new ERR_INVALID_ARG_VALUE('encoding', encoding, reason);
  }

  if (signal?.aborted)
    throw new AbortError(undefined, { cause: signal.reason });

  const handle = new FSEvent();
  const ignoreMatcher = createIgnoreMatcher(ignore);
  let { promise, resolve } = PromiseWithResolvers<void>();
  const queue: Array<WatchEvent | Error> = [];
  const oncancel = () => {
    handle.close();
    resolve();
  };

  try {
    if (signal) {
      kResistStopPropagation ??= (require('node:internal/event_target') as { kResistStopPropagation: symbol }).kResistStopPropagation;
      signal.addEventListener('abort', oncancel, { __proto__: null, once: true, [kResistStopPropagation as symbol]: true });
    }
    handle.onchange = (status, eventType, filename) => {
      if (status < 0) {
        const error = watchError(status, filename);
        handle.close();
        ArrayPrototypePush(queue, error);
        resolve();
        return;
      }
      // Filter events if ignore matcher is set and filename is available
      if (filename != null && ignoreMatcher?.(filename as string)) {
        return;
      }
      if (queue.length < maxQueue) {
        ArrayPrototypePush(queue, { __proto__: null, eventType, filename } as WatchEvent);
        resolve();
      } else if (overflow === 'error') {
        queue.length = 0;
        ArrayPrototypePush(queue, new ERR_FS_WATCH_QUEUE_OVERFLOW(maxQueue));
        resolve();
      } else {
        process.emitWarning('fs.watch maxQueue exceeded');
      }
    };

    const err = handle.start(path, persistent, recursive, encoding);
    if (err) {
      const error = watchError(err, path);
      handle.close();
      throw error;
    }

    while (!signal?.aborted) {
      await promise;
      while (queue.length) {
        const item = ArrayPrototypeShift(queue) as WatchEvent | Error;
        if (item instanceof Error) {
          throw item;
        } else {
          yield item;
        }
      }
      ({ promise, resolve } = PromiseWithResolvers<void>());
    }
    if (signal?.aborted) {
      throw new AbortError(undefined, { cause: signal?.reason });
    }
  } finally {
    handle.close();
    signal?.removeEventListener('abort', oncancel);
  }
}

const mod = {
  createIgnoreMatcher,
  FSWatcher,
  StatWatcher,
  kFSWatchStart,
  kFSStatWatcherStart,
  kFSStatWatcherAddOrCleanRef,
  watch,
};
export { createIgnoreMatcher, FSWatcher, StatWatcher, watch };
export default mod;
export { mod as 'module.exports' };
