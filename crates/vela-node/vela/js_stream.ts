// Ported from Node.js v26.12.1, src/js_stream.cc (MIT: see crates/vela-node/LICENSE).
// `internalBinding('js_stream')`: a stream handle whose reads, writes and shutdown are
// functions its owner (`internal/js_stream_socket`) sets on it.

import { StreamBase, type ShutdownWrap, type WriteWrap } from 'vela:node/stream_wrap';
import {
  destroyNativeResource,
  enterNativeScope,
  leaveNativeScope,
  newNativeResource,
  symbols,
} from 'node:internal/async_hooks';
import { UV_EOF, UV_EPROTO } from 'node:internal/uv';

const { createExternal } = internalBinding('util');
const { ObjectDefineProperties } = primordials;
const { owner_symbol } = symbols;

class JSStream extends StreamBase {
  #external: object | undefined = undefined;
  #made = newNativeResource(this, 'JSSTREAM');
  declare isClosing?: () => boolean;
  declare onreadstart?: () => number;
  declare onreadstop?: () => number;
  declare onshutdown?: (req: ShutdownWrap) => number;
  declare onwrite?: (req: WriteWrap, bufs: Uint8Array[]) => number;

  constructor() {
    super();
    // Node's are not on the object.
    ObjectDefineProperties(this, {
      reading: { __proto__: null, enumerable: false },
      [owner_symbol]: { __proto__: null, enumerable: false },
    });
  }

  /** A V8 External. */
  get _externalStream(): object {
    return this.#external ??= createExternal();
  }

  close(_callback?: () => void): void {}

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
    this.#enter(() => this.emitRead(chunk));
  }

  emitEOF(): void {
    this.#enter(() => this.emitEnd(UV_EOF));
  }

  #enter(run: () => void): void {
    enterNativeScope(this.#made, this);
    let failed = true;
    try {
      run();
      failed = false;
    } finally {
      leaveNativeScope(failed);
    }
  }

  getAsyncId(): number {
    return this.#made.asyncId;
  }

  getProviderType(): string {
    return 'JSSTREAM';
  }

  asyncReset(resource?: object): void {
    destroyNativeResource(this.#made);
    this.#made = newNativeResource(resource ?? this, 'JSSTREAM');
  }
}

const jsStreamBinding = { JSStream };

export { JSStream, jsStreamBinding, jsStreamBinding as 'module.exports' };
export default jsStreamBinding;
