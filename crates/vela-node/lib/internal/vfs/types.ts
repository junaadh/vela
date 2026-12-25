// The shapes Node's vfs passes around (its JSDoc's `object`s).

import type { AbortSignal } from 'node:internal/abort_controller';

export interface VfsOptions {
  __proto__?: null;
  encoding?: string | null;
  flag?: string | number;
  flags?: string | number;
  mode?: number;
  recursive?: boolean;
  withFileTypes?: boolean;
  bigint?: boolean;
  force?: boolean;
  errorOnExist?: boolean;
  filter?: (src: string, dest: string) => boolean | Promise<boolean>;
  persistent?: boolean;
  interval?: number;
  signal?: AbortSignal;
  overwrite?: boolean;
  start?: number;
  end?: number;
  fd?: number;
  autoClose?: boolean;
  emitClose?: boolean;
  highWaterMark?: number;
  moduleHooks?: boolean;
  virtualCwd?: boolean;
  emitExperimentalWarning?: boolean;
  throwIfNoEntry?: boolean;
  bufferSize?: number;
  retryDelay?: number;
  maxRetries?: number;
  length?: number;
  offset?: number;
  position?: number | null;
  dereference?: boolean;
  preserveTimestamps?: boolean;
  nlink?: number;
  uid?: number;
  gid?: number;
  atimeMs?: number;
  mtimeMs?: number;
  ctimeMs?: number;
  birthtimeMs?: number;
  maxQueue?: number;
  flush?: boolean;
  type?: string | number;
  overflow?: string;
}

/** A time as `fs.utimes` takes it. */
export type TimeArg = Date | number | string;
export type VfsFunction = (...args: never[]) => unknown;
/** What a provider's `watch` and `watchFile` give: its own watcher, or fs's. */
export interface Watcher {
  on(event: string, listener: VfsFunction): unknown;
}
/** A Node-style callback. */
export type Callback = (err: Error | null, value?: unknown, extra?: unknown) => void;

/** What an open's flags allow. */
export interface Access {
  __proto__?: null;
  readable: boolean;
  writable: boolean;
  create: boolean;
  exclusive: boolean;
  truncate: boolean;
  append: boolean;
}

/** A thrown system error, as far as its code is looked at. */
export interface CodedError extends Error {
  code?: string;
  errno?: number;
}
