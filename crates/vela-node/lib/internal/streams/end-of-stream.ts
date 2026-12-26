// Ported from https://github.com/mafintosh/end-of-stream with
// permission from the author, Mathias Buus (@mafintosh).
// Ported from Node.js v26.12.1, lib/internal/streams/end-of-stream.js (MIT: see crates/vela-node/LICENSE).
// The code is Node's; Vela's changes are types, ES module imports and exports in place of
// `require` and `module.exports`, and omitting async_hooks/AsyncContextFrame binding
// until Vela has async_hooks.

const {
  Promise,
  PromisePrototypeThen,
  ReflectApply,
  Symbol,
  Boolean,
} = primordials;
// A unique symbol keeps its type only in a binding that declares it.
const SymbolDispose: typeof globalThis.Symbol.dispose = primordials.SymbolDispose;

import {
  AbortError,
  codes,
} from 'node:internal/errors';
const {
  ERR_INVALID_ARG_TYPE,
  ERR_STREAM_PREMATURE_CLOSE,
} = codes;
import {
  kEmptyObject,
  once,
} from 'node:internal/util';
import {
  validateAbortSignal,
  validateFunction,
  validateObject,
  validateBoolean,
} from 'node:internal/validators';
import {
  isClosed,
  isReadable,
  isReadableNodeStream,
  isReadableStream,
  isReadableFinished,
  isReadableErrored,
  isWritable,
  isWritableNodeStream,
  isWritableStream,
  isWritableFinished,
  isWritableErrored,
  isNodeStream,
  willEmitClose as _willEmitClose,
  kIsClosedPromise,
  type NodeStream,
  type WebStreamLike,
} from 'node:internal/streams/utils';
import type { AbortSignal } from 'node:internal/abort_controller';
import { AsyncResource } from 'node:async_hooks';
import { enabledHooksExist } from 'node:internal/async_hooks';
import AsyncContextFrame from 'node:internal/async_context_frame';

type AbortListenerModule = typeof import('node:internal/events/abort_listener');

// Lazy load
let addAbortListener: AbortListenerModule['addAbortListener'] | undefined;

// Internal only: if eos() can settle immediately, invoke the callback before
// returning cleanup. Callers must tolerate cleanup yet to be assigned.
const kEosNodeSynchronousCallback: unique symbol =
  Symbol('kEosNodeSynchronousCallback') as typeof kEosNodeSynchronousCallback;

/** An error reported by `eos()` or `finished()`. */
export type StreamError = Error & { code?: string };

/** Callback passed to `eos()`. */
export type EosCallback = (this: NodeStream | WebStreamLike, err?: StreamError | null) => void;

/** Options accepted by `eos()` and `finished()`. */
export interface EosOptions {
  readable?: boolean;
  writable?: boolean;
  error?: boolean;
  signal?: AbortSignal;
  cleanup?: boolean;
  [kEosNodeSynchronousCallback]?: boolean;
}

function isRequest(stream: NodeStream): boolean {
  return Boolean(stream.setHeader && typeof stream.abort === 'function');
}

const nop = (): void => {};

function bindAsyncResource(fn: EosCallback, type: string): EosCallback {
  const resource = new AsyncResource(type);
  return function(this: NodeStream | WebStreamLike, err?: StreamError | null): void {
    resource.runInAsyncScope(fn, this, err);
  };
}

/**
 * Returns the current stream error tracked by eos(), if any.
 */
function getEosErrored(stream: NodeStream): unknown {
  const errored = isWritableErrored(stream) || isReadableErrored(stream);
  return typeof errored !== 'boolean' && errored || null;
}

/**
 * Returns the error eos() would report from an immediate close, including
 * premature close detection for unfinished readable or writable sides.
 */
function getEosOnCloseError(
  stream: NodeStream,
  readable: boolean,
  readableFinished: boolean | null,
  writable: boolean,
  writableFinished: boolean | null,
): unknown {
  const errored = getEosErrored(stream);
  if (errored) {
    return errored;
  }

  if (readable && !readableFinished && isReadableNodeStream(stream, true)) {
    if (!isReadableFinished(stream, false)) {
      return new ERR_STREAM_PREMATURE_CLOSE();
    }
  }
  if (writable && !writableFinished) {
    if (!isWritableFinished(stream, false)) {
      return new ERR_STREAM_PREMATURE_CLOSE();
    }
  }

  return null;
}

function eos(stream: unknown, callback: EosCallback): () => void;
function eos(stream: unknown, options: EosOptions | null | undefined, callback: EosCallback): () => void;
function eos(
  stream: unknown,
  options?: EosOptions | EosCallback | null,
  callback?: EosCallback,
): () => void {
  let opts: EosOptions;
  let cb: EosCallback;
  if (arguments.length === 2) {
    cb = options as EosCallback;
    opts = kEmptyObject;
  } else if (options == null) {
    opts = kEmptyObject;
    cb = callback!;
  } else {
    validateObject(options, 'options');
    opts = options as EosOptions;
    cb = callback!;
  }
  validateFunction(cb, 'callback');
  validateAbortSignal(opts.signal, 'options.signal');

  if (isReadableStream(stream) || isWritableStream(stream)) {
    return eosWeb(stream, opts, cb);
  }

  if (!isNodeStream(stream)) {
    throw new ERR_INVALID_ARG_TYPE('stream', ['ReadableStream', 'WritableStream', 'Stream'], stream);
  }

  const readable = opts.readable ?? isReadableNodeStream(stream);
  const writable = opts.writable ?? isWritableNodeStream(stream);

  // TODO (ronag): Improve soft detection to include core modules and
  // common ecosystem modules that do properly emit 'close' but fail
  // this generic check.
  let willEmitClose = (
    _willEmitClose(stream) &&
    isReadableNodeStream(stream) === readable &&
    isWritableNodeStream(stream) === writable
  );
  let writableFinished = isWritableFinished(stream, false);
  let readableFinished = isReadableFinished(stream, false);

  const wState = stream._writableState;
  const rState = stream._readableState;

  // undefined: to be determined, null: no error, else: an error occurred
  let immediateResult: unknown;
  if (isClosed(stream)) {
    immediateResult = getEosOnCloseError(
      stream,
      readable,
      readableFinished,
      writable,
      writableFinished,
    );
  } else if (wState?.errorEmitted || rState?.errorEmitted) {
    if (!willEmitClose) {
      immediateResult = getEosErrored(stream);
    }
  } else if (
    !readable &&
    (!willEmitClose || isReadable(stream)) &&
    (writableFinished || isWritable(stream) === false) &&
    (wState == null || wState.pendingcb === undefined || wState.pendingcb === 0)
  ) {
    immediateResult = getEosErrored(stream);
  } else if (
    !writable &&
    (!willEmitClose || isWritable(stream)) &&
    (readableFinished || isReadable(stream) === false)
  ) {
    immediateResult = getEosErrored(stream);
  } else if (rState && stream.req && stream.aborted) {
    immediateResult = getEosErrored(stream);
  }
  let cleanup = (): void => {
    cb = nop;
  };
  if (immediateResult !== undefined) {
    if (opts.error !== false) {
      stream.on('error', nop);
      cleanup = (): void => {
        cb = nop;
        stream.removeListener('error', nop);
      };
    }
  } else if (opts.signal?.aborted) {
    immediateResult = new AbortError(undefined, { cause: opts.signal.reason });
  }
  if (immediateResult !== undefined && opts[kEosNodeSynchronousCallback]) {
    ReflectApply(cb, stream, immediateResult === null ? [] : [immediateResult]);
    return cleanup;
  }

  if (AsyncContextFrame.current() || enabledHooksExist() || AsyncContextFrame.enabled) {
    cb = bindAsyncResource(cb, 'STREAM_END_OF_STREAM');
  }

  if (immediateResult !== undefined) {
    process.nextTick(() => ReflectApply(cb, stream, immediateResult === null ? [] : [immediateResult]));
    return cleanup;
  }

  let wrappedCb: (this: NodeStream | WebStreamLike, ...args: unknown[]) => void = once(
    cb as (this: NodeStream | WebStreamLike, ...args: unknown[]) => void,
  );

  const onlegacyfinish = (): void => {
    if (!stream.writable) {
      onfinish();
    }
  };

  const onfinish = (): void => {
    writableFinished = true;
    // Stream should not be destroyed here. If it is that
    // means that user space is doing something differently and
    // we cannot trust willEmitClose.
    if (stream.destroyed) {
      willEmitClose = false;
    }

    if (willEmitClose && (!stream.readable || readable)) {
      return;
    }

    if (!readable || readableFinished) {
      wrappedCb.call(stream);
    }
  };

  const onend = (): void => {
    readableFinished = true;
    // Stream should not be destroyed here. If it is that
    // means that user space is doing something differently and
    // we cannot trust willEmitClose.
    if (stream.destroyed) {
      willEmitClose = false;
    }

    if (willEmitClose && (!stream.writable || writable)) {
      return;
    }

    if (!writable || writableFinished) {
      wrappedCb.call(stream);
    }
  };

  const onerror = (err: unknown): void => {
    wrappedCb.call(stream, err);
  };

  const onclose = (): void => {
    const error = getEosOnCloseError(stream, readable, readableFinished, writable, writableFinished);
    if (error === null) {
      wrappedCb.call(stream);
    } else {
      wrappedCb.call(stream, error);
    }
  };

  const onrequest = (): void => {
    stream.req?.on('finish', onfinish);
  };

  if (isRequest(stream)) {
    stream.on('complete', onfinish);
    if (!willEmitClose) {
      stream.on('abort', onclose);
    }
    if (stream.req) {
      onrequest();
    } else {
      stream.on('request', onrequest);
    }
  } else if (writable && !wState) { // legacy streams
    stream.on('end', onlegacyfinish);
    stream.on('close', onlegacyfinish);
  }

  // Not all streams will emit 'close' after 'aborted'.
  if (!willEmitClose && typeof stream.aborted === 'boolean') {
    stream.on('aborted', onclose);
  }

  stream.on('end', onend);
  stream.on('finish', onfinish);
  if (opts.error !== false) {
    stream.on('error', onerror);
  }
  stream.on('close', onclose);

  cleanup = (): void => {
    wrappedCb = nop;
    stream.removeListener('aborted', onclose);
    stream.removeListener('complete', onfinish);
    stream.removeListener('abort', onclose);
    stream.removeListener('request', onrequest);
    if (stream.req) stream.req.removeListener('finish', onfinish);
    stream.removeListener('end', onlegacyfinish);
    stream.removeListener('close', onlegacyfinish);
    stream.removeListener('finish', onfinish);
    stream.removeListener('end', onend);
    stream.removeListener('error', onerror);
    stream.removeListener('close', onclose);
  };

  if (opts.signal) {
    const signal = opts.signal;
    const abort = (): void => {
      // Keep it because cleanup removes it.
      const endCallback = wrappedCb;
      cleanup();
      endCallback.call(
        stream,
        new AbortError(undefined, { cause: signal.reason }),
      );
    };
    addAbortListener ??= (require('node:internal/events/abort_listener') as AbortListenerModule).addAbortListener;
    const disposable = addAbortListener(signal, abort);
    const originalCallback = wrappedCb;
    wrappedCb = once((...args: unknown[]) => {
      disposable[SymbolDispose]();
      ReflectApply(originalCallback, stream, args);
    });
  }

  return cleanup;
}

function eosWeb(stream: WebStreamLike, options: EosOptions, callback: EosCallback): () => void {
  // Vela has no async_hooks / AsyncContextFrame yet, so callback is wrapped with once directly.
  let wrappedCb: (this: NodeStream | WebStreamLike, ...args: unknown[]) => void = once(
    callback as (this: NodeStream | WebStreamLike, ...args: unknown[]) => void,
  );

  let isAborted = false;
  let abort = nop;
  if (options.signal) {
    const signal = options.signal;
    abort = (): void => {
      isAborted = true;
      wrappedCb.call(stream, new AbortError(undefined, { cause: signal.reason }));
    };
    if (signal.aborted) {
      process.nextTick(abort);
    } else {
      addAbortListener ??= (require('node:internal/events/abort_listener') as AbortListenerModule).addAbortListener;
      const disposable = addAbortListener(signal, abort);
      const originalCallback = wrappedCb;
      wrappedCb = once((...args: unknown[]) => {
        disposable[SymbolDispose]();
        ReflectApply(originalCallback, stream, args);
      });
    }
  }
  const resolverFn = (...args: unknown[]): void => {
    if (!isAborted) {
      process.nextTick(() => ReflectApply(wrappedCb, stream, args));
    }
  };
  PromisePrototypeThen(
    stream[kIsClosedPromise]!.promise,
    resolverFn,
    resolverFn,
  );
  return nop;
}

function finished(stream: unknown, opts?: EosOptions | null): Promise<void> {
  let autoCleanup = false;
  let normalizedOpts: EosOptions | undefined;
  if (opts === null) {
    normalizedOpts = kEmptyObject;
  } else {
    normalizedOpts = opts;
  }
  if (normalizedOpts?.cleanup) {
    validateBoolean(normalizedOpts.cleanup, 'cleanup');
    autoCleanup = normalizedOpts.cleanup;
  }
  return new Promise<void>((resolve, reject) => {
    const cleanup = eos(stream, normalizedOpts, (err) => {
      if (autoCleanup) {
        cleanup();
      }
      if (err) {
        reject(err);
      } else {
        resolve();
      }
    });
  });
}

export default {
  eos,
  finished,
  kEosNodeSynchronousCallback,
};
export {
  eos,
  finished,
  kEosNodeSynchronousCallback,
};
