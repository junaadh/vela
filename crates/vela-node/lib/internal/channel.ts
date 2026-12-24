// Vela's own, not a port: the channel between a program and the `Worker` it started. The
// child is a process; messages are frames on a pipe to it and on its stdout, and what it was
// told at the start is in variables `process.env` does not show.

import { environment } from 'vela:node/process';

const {
  ArrayPrototypeLastIndexOf,
  ArrayPrototypePush,
  ArrayPrototypeSlice,
  ArrayPrototypeSplice,
  StringPrototypeStartsWith,
} = primordials;

const INTERNAL = '__VELA_';

/** What the parent told this program, by variable name. A program the child starts in turn
 * does not inherit it. */
export const told: Record<string, string | undefined> = primordials.ObjectCreate(null);

/** The program's own environment, as `[name, value, name, value, ...]`. */
export const ownEnvironment: string[] = [];

let startupOptions = '';
const pairs = environment();
for (let i = 0; i < pairs.length; i += 2) {
  if (StringPrototypeStartsWith(pairs[i], INTERNAL)) told[pairs[i]] = pairs[i + 1];
  else {
    ArrayPrototypePush(ownEnvironment, pairs[i], pairs[i + 1]);
    if (pairs[i] === 'NODE_OPTIONS') startupOptions = pairs[i + 1];
  }
}

/** The `NODE_OPTIONS` this program's options came from, which a `Worker` given neither
 * `env` nor `execArgv` has too, whatever `process.env` says by then. */
export function startupNodeOptions(): string {
  return told.__VELA_NODE_OPTIONS ?? startupOptions;
}

/** The options a child starts with: `given`, or the program's own without `-e` and its
 * source, which the child would run instead of its file. */
export function childExecArgv(given: string[] | undefined): string[] {
  const own = process.execArgv;
  if (given !== undefined && given !== own) return given;
  const source = process._eval;
  const at = source === undefined ? -1 : ArrayPrototypeLastIndexOf(own, source);
  if (at <= 0) return own;
  const rest = ArrayPrototypeSlice(own);
  ArrayPrototypeSplice(rest, at - 1, 2);
  return rest;
}

// Takes apart what a child writes to its stdout: frames (`prefix`, the body, a newline),
// which can start anywhere, and the program's own output between them, byte for byte.
export class FrameSplitter {
  #prefix: string;
  #onFrame: (body: string) => void;
  #onOutput: (bytes: Buffer) => void;
  // Latin-1, so one unit is one byte. Either starts with a frame whose end is not here
  // yet, or is what may be the start of a prefix.
  #held = '';
  // How much of `#held` has no newline.
  #searched = 0;

  constructor(prefix: string, onFrame: (body: string) => void, onOutput: (bytes: Buffer) => void) {
    this.#prefix = prefix;
    this.#onFrame = onFrame;
    this.#onOutput = onOutput;
  }

  push(chunk: Buffer): void {
    const prefix = this.#prefix;
    let held = this.#held + chunk.toString('latin1');
    let searched = this.#searched;
    for (;;) {
      const at = held.startsWith(prefix) ? 0 : held.indexOf(prefix);
      if (at < 0) {
        let keep = held.lastIndexOf(prefix[0]);
        if (keep < 0 || !prefix.startsWith(held.slice(keep))) keep = held.length;
        this.#output(held.slice(0, keep));
        held = held.slice(keep);
        searched = 0;
        break;
      }
      if (at > 0) {
        this.#output(held.slice(0, at));
        held = held.slice(at);
        searched = 0;
      }
      const end = held.indexOf('\n', searched);
      if (end < 0) {
        searched = held.length;
        break;
      }
      const body = held.slice(prefix.length, end);
      held = held.slice(end + 1);
      searched = 0;
      // Before the listener runs, which may throw.
      this.#held = held;
      this.#searched = 0;
      let delivered = false;
      try {
        this.#onFrame(body);
        delivered = true;
      } finally {
        // The throw is the program's to handle; the frames after this one still arrive.
        if (!delivered) setImmediate(() => this.push(Buffer.alloc(0)));
      }
    }
    this.#held = held;
    this.#searched = searched;
  }

  // No more is coming: what is held was output after all.
  end(): void {
    const held = this.#held;
    this.#held = '';
    this.#output(held);
  }

  #output(text: string): void {
    if (text !== '') this.#onOutput(Buffer.from(text, 'latin1'));
  }
}

type Read = (fd: number, buf: Buffer, off: number, len: number, pos: null, done: (err: Error | null, n: number) => void) => void;

/** Reads the parent's frames while `open`. `onEnd` hears that the parent closed
 * its end. `onPending` is true while a read is waiting, so the caller can unref it. */
export function readFrames(
  prefix: string,
  open: () => boolean,
  onFrame: (body: string) => void,
  onEnd: () => void,
  onPending?: (pending: boolean) => void,
): void {
  const { read } = require('node:fs') as { read: Read };
  const buf = Buffer.allocUnsafe(65536);
  const frames = new FrameSplitter(prefix, onFrame, () => {});
  const pump = (): void => {
    if (!open()) {
      onPending?.(false);
      return;
    }
    onPending?.(true);
    read(Number(told.__VELA_CHANNEL_FD), buf, 0, buf.length, null, (err, count) => {
      onPending?.(false);
      if (err || !count) {
        onEnd();
        return;
      }
      try {
        frames.push(buf.subarray(0, count));
      } finally {
        pump();
      }
    });
  };
  pump();
}
