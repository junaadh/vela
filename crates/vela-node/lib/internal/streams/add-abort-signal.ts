// Ported from Node.js v26.12.1, lib/internal/streams/add-abort-signal.js (MIT: see crates/vela-node/LICENSE).
// The code is Node's; Vela's changes are types, ES module imports and exports in place of
// `require` and `module.exports`.

// A unique symbol keeps its type only in a binding that declares it.
const SymbolDispose: typeof globalThis.Symbol.dispose = primordials.SymbolDispose;

import {
  AbortError,
  codes,
} from 'node:internal/errors';
const {
  ERR_INVALID_ARG_TYPE,
} = codes;
import {
  isNodeStream,
  isWebStream,
  kControllerErrorFunction,
  type NodeStream,
  type WebStreamLike,
} from 'node:internal/streams/utils';
import { eos } from 'node:internal/streams/end-of-stream';
import type { AbortSignal } from 'node:internal/abort_controller';

type AbortListenerModule = typeof import('node:internal/events/abort_listener');
let addAbortListener: AbortListenerModule['addAbortListener'] | undefined;

// This method is inlined here for readable-stream
// It also does not allow for signal to not exist on the stream
// https://github.com/nodejs/node/pull/36061#discussion_r533718029
function validateAbortSignal(signal: unknown, name: string): asserts signal is AbortSignal {
  if (typeof signal !== 'object' ||
      signal === null ||
      !('aborted' in signal)) {
    throw new ERR_INVALID_ARG_TYPE(name, 'AbortSignal', signal);
  }
}

function addAbortSignal<T extends NodeStream | WebStreamLike>(signal: AbortSignal, stream: T): T {
  validateAbortSignal(signal, 'signal');
  if (!isNodeStream(stream) && !isWebStream(stream)) {
    throw new ERR_INVALID_ARG_TYPE('stream', ['ReadableStream', 'WritableStream', 'Stream'], stream);
  }
  return addAbortSignalNoValidate(signal, stream);
}

function addAbortSignalNoValidate<T extends NodeStream | WebStreamLike>(
  signal: AbortSignal | undefined,
  stream: T,
): T {
  if (typeof signal !== 'object' || signal === null || !('aborted' in signal)) {
    return stream;
  }
  const onAbort = isNodeStream(stream) ?
    (): void => {
      stream.destroy?.(new AbortError(undefined, { cause: signal.reason }));
    } :
    (): void => {
      stream[kControllerErrorFunction]?.(new AbortError(undefined, { cause: signal.reason }));
    };
  if (signal.aborted) {
    onAbort();
  } else {
    addAbortListener ??= (require('node:internal/events/abort_listener') as AbortListenerModule).addAbortListener;
    const disposable = addAbortListener(signal, onAbort);
    eos(stream, disposable[SymbolDispose]);
  }
  return stream;
}

export default {
  addAbortSignal,
  addAbortSignalNoValidate,
};
export {
  addAbortSignal,
  addAbortSignalNoValidate,
};
