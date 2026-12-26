// Vela's own, not a port: the channel between a program and the `Worker` it started. The
// child is a process; messages are frames on a socket, both ways, and what it was told at the
// start is in variables `process.env` does not show.

import { Buffer } from 'node:buffer';
import { environment } from 'vela:node/process';
import { arrived, posted } from 'vela:node/worker_start';

const {
  ArrayPrototypeLastIndexOf,
  ArrayPrototypePush,
  ArrayPrototypeSlice,
  ArrayPrototypeSplice,
  StringPrototypeStartsWith,
  Number,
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

// A frame: a byte for its kind, how long its body is, the body.
const LENGTH_AT = 1;
export const FRAME_HEAD: number = LENGTH_AT + 4;

export const FRAME_ONLINE = 0;
export const FRAME_CLOSE = 1;
/** What it wrote to `process.stdout`. */
export const FRAME_OUTPUT = 2;
export const FRAME_MESSAGE = 3;
/** A worker's uncaught exception, as `serializeError` writes it. */
export const FRAME_ERROR = 4;
/** A message for a port that crossed: the port's number, then as `FRAME_MESSAGE`. */
export const FRAME_PORT_MESSAGE = 5;
/** That such a port was closed: its number. */
export const FRAME_PORT_CLOSE = 6;
/** That a worker's program does not compile: the error's class, message, stack, code and URL, as
 * JSON (`tell_uncompiled` in Rust). */
export const FRAME_UNCOMPILED = 7;

/** What `worker.getHeapSnapshot()` or `getHeapStatistics()` asked for: the bit that asked, then the
 * text of the snapshot, or the statistics as JSON. */
export const FRAME_ANSWER = 8;

/** The bits of what a program asks its worker for (`ask`), which answers though its script runs. The first
 * is the host's: the worker's part of a diagnostic report. */
export const ASK_REPORT = 1;
/** With the numbers in the heap, twice this. */
export const ASK_SNAPSHOT = 2;
export const ASK_STATISTICS = 8;

/** Set in a worker by `worker_threads`: tells the parent of an uncaught exception. */
export const workerHooks: { reportError?: (error: unknown) => void } = {};

/** Makes `frame`, whose body starts at `FRAME_HEAD`, one of kind `kind`. */
export function asFrame(kind: number, frame: Buffer): Buffer {
  frame[0] = kind;
  frame.writeUInt32LE(frame.length - FRAME_HEAD, LENGTH_AT);
  return frame;
}

/** Takes apart what the other side sent: frames, whose ends can be in a later chunk. */
export class FrameSplitter {
  #onFrame: (kind: number, body: Buffer) => void;
  // What came of a frame whose end is not here yet.
  #held: Buffer[] = [];
  #size = 0;
  // From how many bytes on there is more to do.
  #needed = FRAME_HEAD;

  constructor(onFrame: (kind: number, body: Buffer) => void) {
    this.#onFrame = onFrame;
  }

  /** How many bytes of frames it has taken. */
  taken = 0;

  push(chunk: Buffer): void {
    ArrayPrototypePush(this.#held, chunk);
    this.#size += chunk.length;
    while (this.#size >= this.#needed) {
      const bytes = this.#held.length === 1 ? this.#held[0] : Buffer.concat(this.#held);
      const end = FRAME_HEAD + bytes.readUInt32LE(LENGTH_AT);
      if (bytes.length < end) {
        this.#hold(bytes, end);
        return;
      }
      // Before the listener runs, which may throw.
      this.#hold(bytes.subarray(end), FRAME_HEAD);
      this.taken += end;
      let delivered = false;
      try {
        this.#onFrame(bytes[0], bytes.subarray(FRAME_HEAD, end));
        delivered = true;
      } finally {
        // The throw is the program's to handle; the frames after this one still arrive.
        if (!delivered) setImmediate(() => this.push(Buffer.alloc(0)));
      }
    }
  }

  #hold(bytes: Buffer, needed: number): void {
    this.#held = [bytes];
    this.#size = bytes.length;
    this.#needed = needed;
  }
}

/** Reads what the parent sends on the worker's channel, once told to start. */
export class ParentFrames {
  #frames: FrameSplitter;
  #onEnd: () => void;
  #started = false;

  /** `onEnd` hears that the parent closed its end. */
  constructor(onFrame: (kind: number, body: Buffer) => void, onEnd: () => void) {
    this.#frames = new FrameSplitter(onFrame);
    this.#onEnd = onEnd;
  }

  start(): void {
    if (this.#started) return;
    this.#started = true;
    const { Socket } = require('node:net') as typeof import('node:net');
    const socket = new Socket({ fd: Number(told.__VELA_CHANNEL_FD), readable: true, writable: false });
    socket.on('data', (chunk: Buffer) => this.#frames.push(chunk));
    socket.on('end', this.#onEnd);
    socket.on('error', this.#onEnd);
    // The ports keep the thread running, not the read.
    socket.unref();
  }

  /** Reads what is there, without waiting. */
  drain(): void {
    drainFrames(Number(told.__VELA_CHANNEL_FD), 0, this.#frames);
  }
}

/** Gives `frames` all that the other side has posted by now, waiting for what is on its way: its sender
 * goes on whatever its program does. `loop` is as `post` takes it. */
export function drainFrames(fd: number, loop: number, frames: FrameSplitter): void {
  for (;;) {
    const bytes = arrived(fd, frames.taken < posted(loop) ? -1 : 0);
    if (bytes === undefined) return;
    frames.push(Buffer.from(bytes.buffer, bytes.byteOffset, bytes.byteLength));
  }
}
