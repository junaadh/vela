// Node's `internalBinding('fs_event_wrap').FSEvent` (libuv's uv_fs_event, over
// `vela:node/fs_watch`) and `internalBinding('fs').StatWatcher` (uv_fs_poll, over stat
// and a timer). Vela's own code.

import { Buffer } from 'node:buffer';
import { setTimeout, clearTimeout } from 'node:timers';
import { stat, kUsePromises } from 'vela:node/fs_binding';
import { start as hostWatch, next as hostNext, setRefed, stop as hostStop } from 'vela:node/fs_watch';
import { KeepAlive } from 'vela:node/keepalive';
import { checkRead } from 'vela:node/permission';

const {
  ArrayPrototypePush,
  SafeSet,
  BigInt64Array,
  Boolean,
  Float64Array,
} = primordials;

export type FSEventCallback = (status: number, eventType: string, filename: string | Buffer | null) => void;

export class FSEvent {
  onchange: FSEventCallback | null = null;
  #id = 0;
  #keep = new KeepAlive();

  get initialized(): boolean {
    return this.#id !== 0;
  }

  /** 0, or libuv's error number. */
  start(path: string, persistent: boolean, recursive: boolean, encoding: string | null | undefined): number {
    const { 0: errno, 1: id } = hostWatch(path, Boolean(recursive));
    if (errno !== 0) return errno;
    this.#id = id;
    if (!persistent) this.unref();
    this.#pump(id, encoding);
    return 0;
  }

  /** Waits for the kernel's events, one batch after another, until the watch closes. */
  #pump(id: number, encoding: string | null | undefined): void {
    this.#keep.track(hostNext(id)).then((events) => {
      for (let i = 0; i < events.length && this.#id === id; i++) {
        const event = events[i];
        const name = event.slice(1);
        let filename: string | Buffer | null = name;
        if (name === '') filename = null;
        else if (encoding === 'buffer') filename = Buffer.from(name);
        else if (encoding && encoding !== 'utf8' && encoding !== 'utf-8') filename = Buffer.from(name).toString(encoding);
        try {
          this.onchange?.(0, event[0] === 'r' ? 'rename' : 'change', filename);
        } catch (err) {
          process.nextTick(() => {
            throw err;
          });
        }
      }
      if (events.length !== 0 && this.#id === id) this.#pump(id, encoding);
    });
  }

  close(): void {
    if (this.#id === 0) return;
    hostStop(this.#id);
    this.#id = 0;
  }

  ref(): void {
    this.#keep.ref();
    setRefed(this.#id, true);
  }

  unref(): void {
    this.#keep.unref();
    setRefed(this.#id, false);
  }
}

type Stats = Float64Array | BigInt64Array;

/** The fields of a stat that uv_fs_poll compares: dev, mode, uid, gid, ino, size, and the
 * modification, change and birth times. */
const compared = [0, 1, 3, 4, 7, 8, 12, 13, 14, 15, 16, 17];
/** Node's `kFsStatsFieldsNumber`. */
const fields = 18;

/** Those that watch now. */
const watching = new SafeSet<StatWatcher>();

/**
 * Each file `fs.watchFile` watches, for a report: '0' when the loop does not wait for it, '1' when it does, or
 * '2' when that is with a timer; then its path.
 */
export function watchedFiles(): string[] {
  const files: string[] = [];
  watching.forEach((watcher) => ArrayPrototypePush(files, watcher.told()));
  return files;
}

export class StatWatcher {
  /** `stats` holds the current fields, then the previous ones. */
  onchange: ((status: number, stats: Stats) => void) | null = null;
  #bigint: boolean;
  #path = '';
  #interval = 1;
  /** 0 before the first stat, then 1, or the error the last one gave. */
  #polled = 0;
  #last: Stats;
  #timer: ReturnType<typeof setTimeout> | null = null;
  #closed = false;
  #refed = true;
  #keep = new KeepAlive();

  constructor(bigint: boolean) {
    this.#bigint = bigint;
    this.#last = this.#zero(fields);
  }

  #zero(length: number): Stats {
    return this.#bigint ? new BigInt64Array(length) : new Float64Array(length);
  }

  start(path: string, interval: number): number {
    checkRead(path);
    this.#path = path;
    this.#interval = interval || 1;
    watching.add(this);
    this.#poll();
    return 0;
  }

  #poll(): void {
    this.#timer = null;
    this.#keep.track(stat(this.#path, this.#bigint, kUsePromises)).then(
      (current) => {
        if (this.#closed) return;
        const stats = current as Stats;
        const previous = this.#last;
        const changed = this.#polled !== 0 && (this.#polled < 0 || this.#differs(previous, stats));
        this.#last = stats;
        this.#polled = 1;
        this.#next();
        if (changed) this.#report(0, stats, previous);
      },
      (err: { errno: number }) => {
        if (this.#closed) return;
        const repeated = this.#polled === err.errno;
        this.#polled = err.errno;
        this.#next();
        if (!repeated) this.#report(err.errno, this.#zero(fields), this.#last);
      },
    );
  }

  #differs(a: Stats, b: Stats): boolean {
    for (let i = 0; i < compared.length; i++) {
      if (a[compared[i]] !== b[compared[i]]) return true;
    }
    return false;
  }

  #next(): void {
    this.#timer = setTimeout(() => this.#poll(), this.#interval);
    if (!this.#refed) this.#timer.unref();
  }

  #report(status: number, current: Stats, previous: Stats): void {
    const both = this.#zero(2 * fields);
    if (both instanceof BigInt64Array) {
      both.set(current as BigInt64Array, 0);
      both.set(previous as BigInt64Array, fields);
    } else {
      both.set(current as Float64Array, 0);
      both.set(previous as Float64Array, fields);
    }
    this.onchange?.(status, both);
  }

  told(): string {
    return (this.#refed ? this.#timer === null ? '1' : '2' : '0') + this.#path;
  }

  close(): void {
    this.#closed = true;
    watching.delete(this);
    if (this.#timer !== null) clearTimeout(this.#timer);
    this.#timer = null;
    this.#keep.unref();
  }

  ref(): void {
    this.#refed = true;
    this.#keep.ref();
    this.#timer?.ref();
  }

  unref(): void {
    this.#refed = false;
    this.#keep.unref();
    this.#timer?.unref();
  }
}
