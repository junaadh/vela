// Ported from Node.js v26.12.1, src/js_stream.cc (MIT: see crates/vela-node/LICENSE).
// `internalBinding('js_stream')`. The socket in `internal/js_stream_socket` owns the
// callbacks; this object is the handle `net.Socket` would otherwise get from C++.

import { Buffer } from 'node:buffer';
import { type ShutdownWrap, type WriteWrap } from 'node:internal/stream_wrap';

/** The socket a `JSStream` pushes bytes into. */
export interface JSStreamReadTarget {
  push(chunk: unknown): boolean;
  read(size?: number): unknown;
  destroy(error?: Error): unknown;
}

/** Node's `JSStream`: a stream handle whose read, write, and shutdown call back into JS. */
const { createExternal } = internalBinding('util');

class JSStream {
  reading = false;
  owner: JSStreamReadTarget | null = null;
  /** Node's handle field: a V8 External the inspector test prints as `[External: …]`. */
  _externalStream: object = createExternal();
  /** Replaced by the socket. Node's `handle.close`. */
  close: ((cb: () => void) => void) | undefined;
  onreadstart: (() => number) | undefined;
  onreadstop: (() => number) | undefined;
  onshutdown: ((req: ShutdownWrap) => number) | undefined;
  onwrite: ((req: WriteWrap, bufs: Uint8Array[]) => number) | undefined;

  readStart(): number {
    const start = this.onreadstart;
    return start === undefined ? 0 : start();
  }

  readStop(): number {
    const stop = this.onreadstop;
    return stop === undefined ? 0 : stop();
  }

  /** Node's `StreamBase::Shutdown`. A `0` return stays pending until `finishShutdown`. */
  shutdown(req: ShutdownWrap): number {
    const shutdown = this.onshutdown;
    return shutdown === undefined ? 0 : shutdown(req);
  }

  /** One buffer, the path `writeGeneric` uses for `encoding === 'buffer'`. */
  writeBuffer(req: WriteWrap, data: Uint8Array): number {
    const write = this.onwrite;
    return write === undefined ? 0 : write(req, [data]);
  }

  finishShutdown(req: ShutdownWrap, errCode: number): void {
    const done = req.oncomplete;
    if (done !== undefined) done(errCode, this, undefined);
  }

  finishWrite(req: WriteWrap, errCode: number): void {
    const done = req.oncomplete;
    if (done !== undefined) done(errCode, this, req);
  }

  /** Copy `chunk` into the owner, the way `JSStream::ReadBuffer` emits a read. */
  readBuffer(chunk: Uint8Array): void {
    const owner = this.owner;
    if (owner === null) return;
    const copy = Buffer.from(chunk.buffer, chunk.byteOffset, chunk.byteLength);
    if (!owner.push(copy)) {
      this.reading = false;
      const err = this.readStop();
      if (err !== 0) owner.destroy();
    }
  }

  /** `JSStream::EmitEOF`: a zero-length read, then `read(0)` so `'end'` fires. */
  emitEOF(): void {
    const owner = this.owner;
    if (owner === null) return;
    owner.push(null);
    owner.read(0);
  }
}

const jsStreamBinding = { JSStream };

export { JSStream, jsStreamBinding, jsStreamBinding as 'module.exports' };
export default jsStreamBinding;
