// Vela's own, not a port: the channel between a program and the `Worker` it started. The
// child is a process; messages are frames on a pipe to it and on its stdout, and what it was
// told at the start is in variables `process.env` does not show.

import { Buffer } from 'node:buffer';
import { environment } from 'vela:node/process';
import { arrived, posted } from 'vela:node/worker_start';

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

// A frame: the prefix, a byte for its kind, how long its body is, the body.
const PREFIX = Buffer.from('\x00__VELA_WT_IPC__:', 'latin1');
const LENGTH_AT = PREFIX.length + 1;
export const FRAME_HEAD: number = LENGTH_AT + 4;

export const FRAME_ONLINE = 0;
export const FRAME_CLOSE = 1;
export const FRAME_OUTPUT = 2;
export const FRAME_MESSAGE = 3;
/** A worker's uncaught exception, as `serializeError` writes it. */
export const FRAME_ERROR = 4;
/** A message for a port that crossed: the port's number, then as `FRAME_MESSAGE`. */
export const FRAME_PORT_MESSAGE = 5;
/** That such a port was closed: its number. */
export const FRAME_PORT_CLOSE = 6;

/** Set in a worker by `worker_threads`: tells the parent of an uncaught exception. */
export const workerHooks: { reportError?: (error: unknown) => void } = {};

/** Makes `frame`, whose body starts at `FRAME_HEAD`, one of kind `kind`. */
export function asFrame(kind: number, frame: Buffer): Buffer {
  PREFIX.copy(frame);
  frame[PREFIX.length] = kind;
  frame.writeUInt32LE(frame.length - FRAME_HEAD, LENGTH_AT);
  return frame;
}

// Takes apart what a child writes to its stdout: frames, which can start anywhere, and the
// program's own output between them, byte for byte.
export class FrameSplitter {
  #onFrame: (kind: number, body: Buffer) => void;
  #onOutput: (bytes: Buffer) => void;
  // What came of a frame whose end is not here yet, or of what may be the start of one.
  #held: Buffer[] = [];
  #size = 0;
  // From how many bytes on there is more to do.
  #needed = 0;

  constructor(onFrame: (kind: number, body: Buffer) => void, onOutput: (bytes: Buffer) => void) {
    this.#onFrame = onFrame;
    this.#onOutput = onOutput;
  }

  /** How many bytes of frames it has taken. */
  taken = 0;

  push(chunk: Buffer): void {
    ArrayPrototypePush(this.#held, chunk);
    this.#size += chunk.length;
    if (this.#size < this.#needed) return;
    let bytes = this.#take();
    while (bytes.length > 0) {
      const at = frameStart(bytes);
      if (at > 0) {
        this.#onOutput(bytes.subarray(0, at));
        bytes = bytes.subarray(at);
        continue;
      }
      if (bytes.length < FRAME_HEAD) {
        // The next byte may show that it is no frame.
        this.#hold(bytes, 0);
        return;
      }
      const end = FRAME_HEAD + bytes.readUInt32LE(LENGTH_AT);
      if (bytes.length < end) {
        this.#hold(bytes, end);
        return;
      }
      // Before the listener runs, which may throw.
      this.#hold(bytes.subarray(end), 0);
      this.taken += end;
      let delivered = false;
      try {
        this.#onFrame(bytes[PREFIX.length], bytes.subarray(FRAME_HEAD, end));
        delivered = true;
      } finally {
        // The throw is the program's to handle; the frames after this one still arrive.
        if (!delivered) setImmediate(() => this.push(Buffer.alloc(0)));
      }
      bytes = this.#take();
    }
  }

  // No more is coming: what is held was output after all.
  end(): void {
    const bytes = this.#take();
    if (bytes.length > 0) this.#onOutput(bytes);
  }

  #hold(bytes: Buffer, needed: number): void {
    this.#held = bytes.length > 0 ? [bytes] : [];
    this.#size = bytes.length;
    this.#needed = needed;
  }

  #take(): Buffer {
    const held = this.#held;
    const bytes = held.length === 1 ? held[0] : Buffer.concat(held);
    this.#hold(bytes.subarray(0, 0), 0);
    return bytes;
  }
}

/** Where the first frame of `bytes` starts, or what may be one at their end. */
function frameStart(bytes: Buffer): number {
  const at = bytes.indexOf(PREFIX);
  if (at >= 0) return at;
  const start = bytes.lastIndexOf(PREFIX[0]);
  if (start < 0 || bytes.length - start >= PREFIX.length) return bytes.length;
  return bytes.compare(PREFIX, 0, bytes.length - start, start) === 0 ? start : bytes.length;
}

/** Reads what the parent sends on the worker's channel, once told to start. */
export class ParentFrames {
  #frames: FrameSplitter;
  #onEnd: () => void;
  #started = false;

  /** `onEnd` hears that the parent closed its end. */
  constructor(onFrame: (kind: number, body: Buffer) => void, onEnd: () => void) {
    this.#frames = new FrameSplitter(onFrame, () => {});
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
