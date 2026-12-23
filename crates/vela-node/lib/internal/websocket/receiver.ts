// Ported from Node.js v26.12.1's undici, lib/web/websocket/{receiver,permessage-deflate}.js (MIT: see crates/vela-node/LICENSE).

import { Buffer } from 'node:buffer';
import { Writable } from 'node:stream';
import { constants, createInflateRaw } from 'node:zlib';
import { TextDecoder } from 'node:internal/encoding';
import { failWebsocketConnection, type Handler } from 'node:internal/websocket/connection';
import { CLOSING, Opcode, createFrame } from 'node:internal/websocket/frame';

const {
  ArrayPrototypePush,
  ArrayPrototypeShift,
  Error,
  NumberParseInt,
  RegExpPrototypeExec,
} = primordials;

const MAX_FRAGMENTS = 131072;
const MAX_PAYLOAD = 128 * 1024 * 1024;
const TOO_LARGE = 'Payload size exceeds maximum allowed size';

const decoder = new TextDecoder('utf-8', { fatal: true });

/** The text of `bytes`; throws when they are not UTF-8. */
export function utf8Decode(bytes: Uint8Array): string {
  return decoder.decode(bytes);
}

type InflateRaw = ReturnType<typeof createInflateRaw>;

class MessageSizeExceededError extends Error {}

const TAIL = Buffer.from([0x00, 0x00, 0xff, 0xff]);

/** Decompresses the messages of the permessage-deflate extension. */
class PerMessageDeflate {
  #inflate: InflateRaw | null = null;
  #serverMaxWindowBits: string | undefined;
  #parts: Buffer[] = [];
  #length = 0;

  constructor(extensions: Map<string, string>) {
    this.#serverMaxWindowBits = extensions.get('server_max_window_bits');
  }

  #start(callback: (error: Error | null, data?: Buffer) => void): InflateRaw | undefined {
    let windowBits: number = constants.Z_DEFAULT_WINDOWBITS;
    if (this.#serverMaxWindowBits) {
      windowBits = NumberParseInt(this.#serverMaxWindowBits, 10);
      if (RegExpPrototypeExec(/^[0-9]+$/, this.#serverMaxWindowBits) === null || windowBits < 8 || windowBits > 15) {
        callback(new Error('Invalid server_max_window_bits'));
        return undefined;
      }
    }
    const inflate = createInflateRaw({ windowBits });
    this.#parts = [];
    this.#length = 0;
    inflate.on('data', (data: Buffer) => {
      this.#length += data.length;
      if (this.#length > MAX_PAYLOAD) {
        inflate.removeAllListeners();
        inflate.destroy();
        this.#inflate = null;
        callback(new MessageSizeExceededError(TOO_LARGE));
        return;
      }
      ArrayPrototypePush(this.#parts, data);
    });
    inflate.on('error', (error: Error) => {
      this.#inflate = null;
      callback(error);
    });
    return inflate;
  }

  decompress(chunk: Buffer, fin: boolean, callback: (error: Error | null, data?: Buffer) => void): void {
    const inflate = this.#inflate ??= this.#start(callback) ?? null;
    if (inflate === null) return;
    inflate.write(chunk);
    if (fin) inflate.write(TAIL);
    inflate.flush(() => {
      if (this.#inflate === null) return;
      const full = Buffer.concat(this.#parts, this.#length);
      this.#parts = [];
      this.#length = 0;
      callback(null, full);
    });
  }
}

// What the parser reads next.
const INFO = 0;
const PAYLOAD_LENGTH_16 = 1;
const PAYLOAD_LENGTH_64 = 2;
const READ_DATA = 3;

export interface CloseInfo {
  code: number | undefined;
  reason: string;
  error: boolean;
}

function isValidStatusCode(code: number): boolean {
  if (code >= 1000 && code < 1015) return code !== 1004 && code !== 1005 && code !== 1006;
  return code >= 3000 && code <= 4999;
}

const isControlFrame = (opcode: number): boolean => opcode >= Opcode.Close && opcode <= Opcode.Pong;
const isTextBinaryFrame = (opcode: number): boolean => opcode === Opcode.Text || opcode === Opcode.Binary;

/** Reads frames from what the socket gives. */
export class ByteParser extends Writable {
  #buffers: Buffer[] = [];
  #fragmentsBytes = 0;
  #byteOffset = 0;
  #loop = false;
  #state: number = INFO;
  #opcode: Opcode = Opcode.Continuation;
  #messageType: Opcode = Opcode.Continuation;
  #compressed = false;
  #fin = false;
  #fragmented = false;
  #payloadLength = 0;
  #fragments: Buffer[] = [];
  #deflate: PerMessageDeflate | null;
  #handler: Handler;
  closingInfo: CloseInfo | undefined;

  constructor(handler: Handler, extensions: Map<string, string>) {
    super();
    this.#handler = handler;
    this.#deflate = extensions.has('permessage-deflate') ? new PerMessageDeflate(extensions) : null;
  }

  _write(chunk: Buffer, _encoding: string, callback: () => void): void {
    ArrayPrototypePush(this.#buffers, chunk);
    this.#byteOffset += chunk.length;
    this.#loop = true;
    this.#run(callback);
  }

  #fail(code: number, reason: string): void {
    failWebsocketConnection(this.#handler, code, reason);
  }

  #fits(): boolean {
    if (!isControlFrame(this.#opcode) && this.#payloadLength + this.#fragmentsBytes > MAX_PAYLOAD) {
      this.#fail(1009, TOO_LARGE);
      return false;
    }
    return true;
  }

  /** The first two bytes of a frame: false when they end the connection. */
  #readInfo(buffer: Buffer): boolean {
    const fin = (buffer[0] & 128) !== 0;
    const opcode = (buffer[0] & 15) as Opcode;
    const fragmented = !fin && opcode !== Opcode.Continuation;
    const payloadLength = buffer[1] & 127;
    const rsv1 = (buffer[0] & 64) !== 0;
    let wrong: string | undefined;
    if (!isTextBinaryFrame(opcode) && opcode !== Opcode.Continuation && !isControlFrame(opcode)) {
      wrong = 'Invalid opcode received';
    } else if ((buffer[1] & 128) !== 0) {
      wrong = 'Frame cannot be masked';
    } else if (rsv1 && this.#deflate === null) {
      wrong = 'Expected RSV1 to be clear.';
    } else if ((buffer[0] & 48) !== 0) {
      wrong = 'RSV1, RSV2, RSV3 must be clear';
    } else if (fragmented && !isTextBinaryFrame(opcode)) {
      wrong = 'Invalid frame type was fragmented.';
    } else if (isTextBinaryFrame(opcode) && this.#fragments.length > 0) {
      wrong = 'Expected continuation frame';
    } else if (this.#fragmented && fragmented) {
      wrong = 'Fragmented frame exceeded 125 bytes.';
    } else if (payloadLength > 125 && isControlFrame(opcode)) {
      wrong = 'Control frame either too large or fragmented';
    } else if (opcode === Opcode.Continuation && this.#fragments.length === 0 && !this.#compressed) {
      wrong = 'Unexpected continuation frame';
    }
    if (wrong !== undefined) {
      this.#fail(1002, wrong);
      return false;
    }
    if (isTextBinaryFrame(opcode)) {
      this.#messageType = opcode;
      this.#compressed = rsv1;
    }
    this.#opcode = opcode;
    this.#fin = fin;
    this.#fragmented = fragmented;
    if (payloadLength === 126) {
      this.#state = PAYLOAD_LENGTH_16;
    } else if (payloadLength === 127) {
      this.#state = PAYLOAD_LENGTH_64;
    } else {
      this.#payloadLength = payloadLength;
      this.#state = READ_DATA;
      return this.#fits();
    }
    return true;
  }

  /** Parses what has arrived; `callback` when more is needed. */
  #run(callback: () => void): void {
    while (this.#loop) {
      if (this.#state === READ_DATA) {
        if (this.#byteOffset < this.#payloadLength) return callback();
        const body = this.#consume(this.#payloadLength);
        if (isControlFrame(this.#opcode)) {
          this.#loop = this.#parseControlFrame(body);
          this.#state = INFO;
          const { socket } = this.#handler;
          if (this.#loop && socket !== null && socket.writableNeedDrain) {
            this.#loop = false;
            socket.once('drain', () => {
              if (this.destroyed) return;
              this.#loop = true;
              this.#run(callback);
            });
            return;
          }
        } else if (this.#compressed && this.#deflate !== null) {
          this.#loop = false;
          this.#deflate.decompress(body, this.#fin, (error, data) => {
            if (error !== null || data === undefined) {
              this.#fail(error instanceof MessageSizeExceededError ? 1009 : 1007, error?.message ?? '');
              return;
            }
            if (!this.#writeFragment(data)) return;
            if (this.#fragmentsBytes > MAX_PAYLOAD) {
              this.#fail(1009, TOO_LARGE);
              return;
            }
            if (this.#fin) this.#handler.onMessage(this.#messageType, this.#consumeFragments());
            this.#state = INFO;
            this.#loop = true;
            this.#run(callback);
          });
          return;
        } else {
          if (!this.#writeFragment(body)) return;
          if (this.#fin) this.#handler.onMessage(this.#messageType, this.#consumeFragments());
          this.#state = INFO;
        }
      } else if (this.#state === INFO) {
        if (this.#byteOffset < 2) return callback();
        if (!this.#readInfo(this.#consume(2))) return;
      } else if (this.#state === PAYLOAD_LENGTH_16) {
        if (this.#byteOffset < 2) return callback();
        this.#payloadLength = this.#consume(2).readUInt16BE(0);
        this.#state = READ_DATA;
        if (!this.#fits()) return;
      } else {
        if (this.#byteOffset < 8) return callback();
        const buffer = this.#consume(8);
        const lower = buffer.readUInt32BE(4);
        if (buffer.readUInt32BE(0) !== 0 || lower > 2 ** 31 - 1) {
          this.#fail(1009, 'Received payload length > 2^31 bytes.');
          return;
        }
        this.#payloadLength = lower;
        this.#state = READ_DATA;
        if (!this.#fits()) return;
      }
    }
  }

  /** Takes `n` bytes, which are there, from what has arrived. */
  #consume(n: number): Buffer {
    this.#byteOffset -= n;
    const first = this.#buffers[0];
    if (n === 0) return Buffer.alloc(0);
    if (first.length > n) {
      this.#buffers[0] = first.subarray(n);
      return first.subarray(0, n);
    }
    if (first.length === n) {
      ArrayPrototypeShift(this.#buffers);
      return first;
    }
    const out = Buffer.allocUnsafeSlow(n);
    let offset = 0;
    while (offset < n) {
      const next = this.#buffers[0];
      if (offset + next.length > n) {
        out.set(next.subarray(0, n - offset), offset);
        this.#buffers[0] = next.subarray(n - offset);
        break;
      }
      out.set(next, offset);
      offset += next.length;
      ArrayPrototypeShift(this.#buffers);
    }
    return out;
  }

  #writeFragment(fragment: Buffer): boolean {
    if (this.#fragments.length === MAX_FRAGMENTS) {
      this.#fail(1008, 'Too many message fragments');
      return false;
    }
    this.#fragmentsBytes += fragment.length;
    ArrayPrototypePush(this.#fragments, fragment);
    return true;
  }

  #consumeFragments(): Buffer {
    const fragments = this.#fragments;
    const length = this.#fragmentsBytes;
    this.#compressed = false;
    this.#fragments = [];
    this.#fragmentsBytes = 0;
    if (fragments.length === 1) return fragments[0];
    const output = Buffer.allocUnsafeSlow(length);
    let offset = 0;
    for (let i = 0; i < fragments.length; i++) {
      output.set(fragments[i], offset);
      offset += fragments[i].length;
    }
    return output;
  }

  #parseCloseBody(data: Buffer): CloseInfo {
    const code = data.length >= 2 ? data.readUInt16BE(0) : undefined;
    if (code !== undefined && !isValidStatusCode(code)) {
      return { code: 1002, reason: 'Invalid status code', error: true };
    }
    try {
      // The decoder leaves out a byte order mark.
      return { code, reason: utf8Decode(data.subarray(2)), error: false };
    } catch {
      return { code: 1007, reason: 'Invalid UTF-8', error: true };
    }
  }

  /** Answers a control frame: whether to read on. */
  #parseControlFrame(body: Buffer): boolean {
    const handler = this.#handler;
    if (this.#opcode === Opcode.Close) {
      if (body.length === 1) {
        this.#fail(1002, 'Received close frame with a 1-byte body.');
        return false;
      }
      const info = this.closingInfo = this.#parseCloseBody(body);
      if (info.error) {
        this.#fail(info.code ?? 1002, info.reason);
        return false;
      }
      if (!handler.sentClose && !handler.receivedClose) {
        let answer: Buffer | undefined;
        if (info.code) {
          answer = Buffer.allocUnsafe(2);
          answer.writeUInt16BE(info.code, 0);
        }
        handler.socket?.write(createFrame(Opcode.Close, answer));
        handler.sentClose = true;
      }
      handler.readyState = CLOSING;
      handler.receivedClose = true;
      return false;
    }
    if (this.#opcode === Opcode.Ping) {
      if (!handler.receivedClose) {
        handler.socket?.write(createFrame(Opcode.Pong, body));
        handler.onPing(body);
      }
    } else {
      handler.onPong(body);
    }
    return true;
  }
}
