// Ported from Node.js v26.12.1's undici, lib/web/websocket/{constants,util,frame,sender}.js (MIT: see crates/vela-node/LICENSE).

import { Buffer } from 'node:buffer';
import { randomFillSync } from 'node:crypto';
import type { Blob } from 'node:internal/blob';
import FixedQueue from 'node:internal/fixed_queue';
import type { Socket } from 'node:net';
import { mask } from 'vela:node/buffer';

const { Uint8Array } = primordials;

export const CONNECTING = 0;
export const OPEN = 1;
export const CLOSING = 2;
export const CLOSED = 3;

export const Opcode = {
  Continuation: 0,
  Text: 1,
  Binary: 2,
  Close: 8,
  Ping: 9,
  Pong: 10,
} as const;
export type Opcode = (typeof Opcode)[keyof typeof Opcode];

const MASK_BYTES = 8 * 1024;
let maskBytes: Buffer | null = null;
let maskAt = MASK_BYTES;

/** Where the next mask is in `maskBytes`. */
function nextMask(bytes: Buffer): number {
  if (maskAt === MASK_BYTES) {
    maskAt = 0;
    randomFillSync(bytes, 0, MASK_BYTES);
  }
  const at = maskAt;
  maskAt += 4;
  return at;
}

/** A whole frame with `data`, masked. */
export function createFrame(opcode: Opcode, data: Uint8Array | undefined): Buffer {
  const length = data === undefined ? 0 : data.byteLength;
  const offset = length > 65535 ? 14 : length > 125 ? 8 : 6;
  const frame = Buffer.allocUnsafe(offset + length);
  frame[0] = 128 | opcode;
  if (offset === 6) {
    frame[1] = 128 | length;
  } else if (offset === 8) {
    frame[1] = 128 | 126;
    frame.writeUInt16BE(length, 2);
  } else {
    frame[1] = 128 | 127;
    frame[2] = frame[3] = 0;
    frame.writeUIntBE(length, 4, 6);
  }
  maskBytes ??= Buffer.allocUnsafeSlow(MASK_BYTES);
  const at = nextMask(maskBytes);
  frame[offset - 4] = maskBytes[at];
  frame[offset - 3] = maskBytes[at + 1];
  frame[offset - 2] = maskBytes[at + 2];
  frame[offset - 1] = maskBytes[at + 3];
  if (data !== undefined) {
    frame.set(data, offset);
    mask(frame.subarray(offset), frame.readUInt32LE(offset - 4));
  }
  return frame;
}

interface Queued {
  promise: Promise<void> | null;
  callback: () => void;
  frame: Buffer | null;
}

/** Sends messages in order, though a Blob's bytes come later. */
export class SendQueue {
  #queue = new FixedQueue<Queued>();
  #running = false;
  #socket: Socket;

  constructor(socket: Socket) {
    this.#socket = socket;
  }

  add(opcode: Opcode, bytes: Uint8Array, callback: () => void): void {
    const frame = createFrame(opcode, bytes);
    if (this.#running) {
      this.#queue.push({ promise: null, callback, frame });
    } else {
      this.#socket.write(frame, callback);
    }
  }

  addBlob(blob: Blob, callback: () => void): void {
    const node: Queued = { promise: null, callback, frame: null };
    node.promise = (async () => {
      const bytes = await blob.arrayBuffer();
      node.promise = null;
      node.frame = createFrame(Opcode.Binary, new Uint8Array(bytes));
    })();
    this.#queue.push(node);
    if (!this.#running) this.#run();
  }

  async #run(): Promise<void> {
    this.#running = true;
    while (!this.#queue.isEmpty()) {
      const node = this.#queue.shift();
      if (node === null) break;
      if (node.promise !== null) await node.promise;
      if (node.frame !== null) this.#socket.write(node.frame, node.callback);
    }
    this.#running = false;
  }
}
