// Ported from Node.js v26.12.1, src/stream_wrap.cc (MIT: see crates/vela-node/LICENSE).
// `internalBinding('stream_wrap')`: the shared read-state slots and `WriteWrap`.
// The TCP handle fills `streamBaseState` before it calls `onread`.

/** Node's `StreamBaseStateFields`. */
const kReadBytesOrError = 0;
const kArrayBufferOffset = 1;
const kBytesWritten = 2;
const kLastWriteWasAsync = 3;

/** Indexed by the constants above. One shared state, same as Node's aliased array. */
const streamBaseState: number[] = [0, 0, 0, 0];

/** Node's `WriteWrap`. Tests set `async` and `oncomplete` on the instance. */
class WriteWrap {
  async = false;
  handle: object | undefined;
  oncomplete: ((status: number, handle: object, req: WriteWrap) => void) | undefined;
}

/** Node's `ShutdownWrap`. `oncomplete` is assigned after `shutdown` returns. */
class ShutdownWrap {
  handle: object | undefined;
  oncomplete: ((status: number, handle: object, error: unknown) => void) | undefined;
}

const streamWrap = {
  WriteWrap,
  ShutdownWrap,
  kReadBytesOrError,
  kArrayBufferOffset,
  kBytesWritten,
  kLastWriteWasAsync,
  streamBaseState,
};

export {
  WriteWrap,
  ShutdownWrap,
  kReadBytesOrError,
  kArrayBufferOffset,
  kBytesWritten,
  kLastWriteWasAsync,
  streamBaseState,
  streamWrap,
  streamWrap as 'module.exports',
};
