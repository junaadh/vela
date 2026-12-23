// Ported from Node.js v26.12.1, src/js_stream.cc (MIT: see crates/vela-node/LICENSE).
// `internalBinding('js_stream')`: a stream handle whose reads, writes and shutdown are
// functions its owner (`internal/js_stream_socket`) sets on it.

import { StreamBase, type ShutdownWrap, type WriteWrap } from 'vela:node/stream_wrap';
import { UV_EOF, UV_EPROTO } from 'node:internal/uv';

const { createExternal } = internalBinding('util');

class JSStream extends StreamBase {
  /** Node's handle field: a V8 External the inspector test prints as `[External: …]`. */
  _externalStream: object = createExternal();
  close: (callback?: () => void) => void = () => {};
  declare isClosing?: () => boolean;
  declare onreadstart?: () => number;
  declare onreadstop?: () => number;
  declare onshutdown?: (req: ShutdownWrap) => number;
  declare onwrite?: (req: WriteWrap, bufs: Uint8Array[]) => number;

  readStart(): number {
    return this.onreadstart?.() ?? UV_EPROTO;
  }

  readStop(): number {
    return this.onreadstop?.() ?? UV_EPROTO;
  }

  doShutdown(req: ShutdownWrap): number {
    return this.onshutdown?.(req) ?? UV_EPROTO;
  }

  doWrite(req: WriteWrap, buffers: Uint8Array[]): number {
    return this.onwrite?.(req, buffers) ?? UV_EPROTO;
  }

  finishShutdown(req: ShutdownWrap, status: number): void {
    req.finish(status, this);
  }

  finishWrite(req: WriteWrap, status: number): void {
    req.finish(status);
  }

  readBuffer(chunk: Uint8Array): void {
    this.emitRead(chunk);
  }

  emitEOF(): void {
    this.emitEnd(UV_EOF);
  }
}

const jsStreamBinding = { JSStream };

export { JSStream, jsStreamBinding, jsStreamBinding as 'module.exports' };
export default jsStreamBinding;
